use crate::archive::{self, TEMP_PART_PREFIX};
use crate::models::{CheckpointInfo, ReviewDecisions};
use chrono::Utc;
use jwalk::WalkDir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub const CHECKPOINT_FILENAME: &str = ".takeout-studio-checkpoint.jsonl";
pub const OUTPUT_LOCK_FILENAME: &str = ".takeout-studio.lock";
const CHECKPOINT_VERSION: u32 = 2;
const SYNC_EVERY_N_RECORDS: usize = 32;

/// Cross-process exclusive OS file lock on the export output directory.
pub struct OutputDirLock {
    file: Option<File>,
    path: PathBuf,
}

impl OutputDirLock {
    pub fn acquire(out_root: &Path) -> Result<Self, String> {
        let path = out_root.join(OUTPUT_LOCK_FILENAME);
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("Cannot create output folder lock: {}", e))?;

        match file.try_lock() {
            Ok(()) => Ok(Self {
                file: Some(file),
                path,
            }),
            Err(TryLockError::WouldBlock) => Err(
                "Another Takeout Studio instance is currently exporting to this destination folder."
                    .into(),
            ),
            Err(TryLockError::Error(e)) => {
                Err(format!("Could not lock destination folder: {}", e))
            }
        }
    }
}

impl Drop for OutputDirLock {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
            drop(file);
        }
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum CheckpointRecord {
    Header {
        version: u32,
        config_hash: String,
        created_unix: i64,
    },
    Done(DoneEntry),
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoneEntry {
    pub key: String,
    pub dest_rel: String,
    #[serde(default)]
    pub dest_size: Option<u64>,
    #[serde(default = "default_true")]
    pub metadata_done: bool,
    pub metadata_written: bool,
    #[serde(default = "default_true")]
    pub album_links_done: bool,
    pub hardlinks: u64,
}

impl DoneEntry {
    pub fn is_fully_complete(&self) -> bool {
        self.metadata_done && self.album_links_done
    }
}

#[derive(Debug, Clone)]
pub struct LoadedCheckpoint {
    pub config_hash: String,
    pub created_unix: i64,
    pub entries: Vec<DoneEntry>,
}

pub fn checkpoint_path(out_root: &Path) -> PathBuf {
    out_root.join(CHECKPOINT_FILENAME)
}

/// Removes any leftover `.ts-part-*` staging files or `*_exiftool_tmp` temp files
/// from an earlier crash or hard cancel.
pub fn sweep_stale_part_files(out_root: &Path) {
    for entry in WalkDir::new(out_root).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && (name.starts_with(TEMP_PART_PREFIX) || name.ends_with("_exiftool_tmp"))
        {
            let _ = fs::remove_file(path);
        }
    }
}

/// Validates that a stored checkpoint destination path is a safe relative path
/// containing only normal path segments (no `..`, root, drive/UNC prefix, or control chars).
pub fn is_safe_relative_path(rel: &str) -> bool {
    if rel.is_empty() || rel.contains(['\0', '\r', '\n']) {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() || archive::has_unsafe_archive_component(path) {
        return false;
    }
    let mut has_component = false;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => has_component = true,
            _ => return false,
        }
    }
    has_component
}

/// Source-qualified per-entry checkpoint key combining source identity, logical path, and byte size.
pub fn entry_key(source_tag: &str, logical_path: &Path, size: u64) -> String {
    let norm = logical_path.to_string_lossy().replace('\\', "/");
    format!("{}|{}::{}", source_tag, norm, size)
}

/// Stable BLAKE3 hash of all decision fields and normalized source paths.
pub fn compute_config_hash(d: &ReviewDecisions, source_paths: &[String]) -> String {
    let mut norm_sources: Vec<String> = source_paths
        .iter()
        .map(|s| {
            fs::canonicalize(s)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| s.replace('\\', "/"))
        })
        .collect();
    norm_sources.sort();

    let payload = format!(
        "v{}|src={}|out={}|alb={}|tz={}|dup={}|miss={}|amb={}|susp={}|trash={}|corr={}|ext={}|fav={}|ppl={}",
        CHECKPOINT_VERSION,
        norm_sources.join(";"),
        d.output_mode.as_str(),
        d.album_mode.as_str(),
        d.timezone_mode.as_str(),
        d.duplicate_rule.as_str(),
        d.missing_date_rule.as_str(),
        d.ambiguous_rule.as_str(),
        d.suspicious_date_rule.as_str(),
        d.skip_trash,
        d.skip_corrupted,
        d.fix_wrong_extensions,
        d.write_favorites,
        d.write_people_tags,
    );
    blake3::hash(payload.as_bytes()).to_hex().to_string()
}

/// Reads an existing checkpoint, ignores any truncated/corrupted trailing line
/// from a hard power cut, compacts multiple updates for the same key (latest wins),
/// and retains only entries whose exported file still exists inside `out_root`
/// with the recorded byte size.
pub fn load_valid_checkpoint(out_root: &Path) -> Option<LoadedCheckpoint> {
    let canon_root = fs::canonicalize(out_root).ok()?;
    let path = checkpoint_path(out_root);
    let file = File::open(&path).ok()?;
    let reader = BufReader::new(file);

    let mut config_hash = String::new();
    let mut created_unix = 0i64;
    let mut latest_by_key: HashMap<String, DoneEntry> = HashMap::new();
    let mut key_order: Vec<String> = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<CheckpointRecord>(trimmed) else {
            continue;
        };

        match record {
            CheckpointRecord::Header {
                version,
                config_hash: hash,
                created_unix: ts,
            } => {
                if version == CHECKPOINT_VERSION {
                    config_hash = hash;
                    created_unix = ts;
                }
            }
            CheckpointRecord::Done(entry) => {
                let Some(expected_size) = entry.dest_size else {
                    continue;
                };
                if !is_safe_relative_path(&entry.dest_rel) {
                    continue;
                }
                let full_dest = out_root.join(&entry.dest_rel);
                let Ok(canon_dest) = fs::canonicalize(&full_dest) else {
                    continue;
                };
                if !canon_dest.starts_with(&canon_root) {
                    continue;
                }
                let Ok(meta) = fs::metadata(&canon_dest) else {
                    continue;
                };
                if !meta.is_file() || meta.len() != expected_size {
                    continue;
                }
                if !latest_by_key.contains_key(&entry.key) {
                    key_order.push(entry.key.clone());
                }
                latest_by_key.insert(entry.key.clone(), entry);
            }
        }
    }

    let entries: Vec<DoneEntry> = key_order
        .into_iter()
        .filter_map(|k| latest_by_key.remove(&k))
        .collect();

    if entries.is_empty() {
        return None;
    }

    Some(LoadedCheckpoint {
        config_hash,
        created_unix,
        entries,
    })
}

/// Summarizes any existing checkpoint in `out_root` for the preflight UI.
pub fn inspect_checkpoint(
    out_root: &Path,
    source_paths: &[String],
    decisions: Option<&ReviewDecisions>,
) -> Option<CheckpointInfo> {
    let loaded = load_valid_checkpoint(out_root)?;
    let config_matches = match decisions {
        Some(d) => {
            !loaded.config_hash.is_empty()
                && loaded.config_hash == compute_config_hash(d, source_paths)
        }
        None => true,
    };

    let completed_count = loaded
        .entries
        .iter()
        .filter(|e| e.is_fully_complete())
        .count() as u64;
    let partial_count = (loaded.entries.len() as u64).saturating_sub(completed_count);

    Some(CheckpointInfo {
        completed_count,
        partial_count,
        config_matches,
        created_unix: loaded.created_unix,
    })
}

pub fn remove_checkpoint(out_root: &Path) {
    let _ = fs::remove_file(checkpoint_path(out_root));
    let _ = fs::remove_file(out_root.join(format!("{}.tmp", CHECKPOINT_FILENAME)));
}

struct WriterState {
    file: File,
    pending_since_sync: usize,
}

pub struct CheckpointWriter {
    state: Mutex<WriterState>,
}

impl CheckpointWriter {
    /// Atomically writes `.takeout-studio-checkpoint.jsonl` via a `.tmp` file, `sync_data()`,
    /// and `rename` so a crash during startup never truncates existing resume progress,
    /// then opens the finalized file in append mode.
    pub fn open_with_seed(
        out_root: &Path,
        config_hash: &str,
        seed_entries: &[DoneEntry],
    ) -> io::Result<Self> {
        let final_path = checkpoint_path(out_root);
        let tmp_path = out_root.join(format!("{}.tmp", CHECKPOINT_FILENAME));

        {
            let tmp_file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp_path)?;

            {
                let mut writer = BufWriter::new(&tmp_file);
                let header = CheckpointRecord::Header {
                    version: CHECKPOINT_VERSION,
                    config_hash: config_hash.to_string(),
                    created_unix: Utc::now().timestamp(),
                };
                serde_json::to_writer(&mut writer, &header)?;
                writer.write_all(b"\n")?;

                for entry in seed_entries {
                    let rec = CheckpointRecord::Done(entry.clone());
                    serde_json::to_writer(&mut writer, &rec)?;
                    writer.write_all(b"\n")?;
                }
                writer.flush()?;
            }

            tmp_file.sync_data()?;
        }

        if let Err(err) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        let file = OpenOptions::new().append(true).open(&final_path)?;

        Ok(Self {
            state: Mutex::new(WriterState {
                file,
                pending_since_sync: 0,
            }),
        })
    }

    /// Appends a job checkpoint record (either partial after file copy or complete after
    /// metadata + album links) with its verified destination byte size.
    #[allow(clippy::too_many_arguments)]
    pub fn record_state(
        &self,
        key: &str,
        out_root: &Path,
        dest: &Path,
        metadata_done: bool,
        metadata_written: bool,
        album_links_done: bool,
        hardlinks: u64,
    ) -> io::Result<()> {
        let rel_path = dest.strip_prefix(out_root).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Checkpoint destination lies outside output directory",
            )
        })?;
        let dest_rel = rel_path.to_string_lossy().replace('\\', "/");
        if !is_safe_relative_path(&dest_rel) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Checkpoint destination path is not a safe relative path",
            ));
        }

        let dest_size = fs::metadata(dest)?.len();

        let rec = CheckpointRecord::Done(DoneEntry {
            key: key.to_string(),
            dest_rel,
            dest_size: Some(dest_size),
            metadata_done,
            metadata_written,
            album_links_done,
            hardlinks,
        });

        let mut line = serde_json::to_string(&rec).map_err(io::Error::other)?;
        line.push('\n');

        let mut guard = self
            .state
            .lock()
            .map_err(|_| io::Error::other("Checkpoint lock poisoned"))?;

        guard.file.write_all(line.as_bytes())?;
        guard.pending_since_sync += 1;

        if guard.pending_since_sync >= SYNC_EVERY_N_RECORDS {
            guard.file.sync_data()?;
            guard.pending_since_sync = 0;
        }

        Ok(())
    }

    /// Convenience wrapper for recording a fully completed job.
    #[cfg(test)]
    pub fn record(
        &self,
        key: &str,
        out_root: &Path,
        dest: &Path,
        metadata_written: bool,
        hardlinks: u64,
    ) -> io::Result<()> {
        self.record_state(key, out_root, dest, true, metadata_written, true, hardlinks)
    }

    /// Explicitly flushes and syncs any pending checkpoint lines to disk.
    pub fn flush_and_sync(&self) -> io::Result<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| io::Error::other("Checkpoint lock poisoned"))?;

        guard.file.flush()?;
        if guard.pending_since_sync > 0 {
            guard.file.sync_data()?;
            guard.pending_since_sync = 0;
        }

        Ok(())
    }
}

impl Drop for CheckpointWriter {
    fn drop(&mut self) {
        let _ = self.flush_and_sync();
    }
}
