use crate::models::{CheckpointInfo, ReviewDecisions};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const CHECKPOINT_FILENAME: &str = ".takeout-studio-checkpoint.jsonl";
const CHECKPOINT_VERSION: u32 = 1;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoneEntry {
    pub key: String,
    pub dest_rel: String,
    pub metadata_written: bool,
    pub hardlinks: u64,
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

/// Canonical per-entry key combining normalized logical path and byte size.
pub fn entry_key(logical_path: &Path, size: u64) -> String {
    let norm = logical_path.to_string_lossy().replace('\\', "/");
    format!("{}::{}", norm, size)
}

/// Stable BLAKE3 hash of all decision fields that affect output paths or metadata.
pub fn compute_config_hash(d: &ReviewDecisions) -> String {
    let payload = format!(
        "v{}|out={}|alb={}|tz={}|dup={}|miss={}|amb={}|susp={}|trash={}|corr={}|ext={}|fav={}|ppl={}",
        CHECKPOINT_VERSION,
        d.output_mode,
        d.album_mode,
        d.timezone_mode,
        d.duplicate_rule,
        d.missing_date_rule,
        d.ambiguous_rule,
        d.suspicious_date_rule,
        d.skip_trash,
        d.skip_corrupted,
        d.fix_wrong_extensions,
        d.write_favorites,
        d.write_people_tags,
    );
    blake3::hash(payload.as_bytes()).to_hex().to_string()
}

/// Reads an existing checkpoint, ignores any truncated/corrupted trailing line
/// from a hard power cut, and retains only entries whose exported file still exists on disk.
pub fn load_valid_checkpoint(out_root: &Path) -> Option<LoadedCheckpoint> {
    let path = checkpoint_path(out_root);
    let file = File::open(&path).ok()?;
    let reader = BufReader::new(file);

    let mut config_hash = String::new();
    let mut created_unix = 0i64;
    let mut seen_keys = HashSet::new();
    let mut entries = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<CheckpointRecord>(trimmed) else {
            // Silently ignore a partial/corrupted trailing line from a crash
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
                if seen_keys.contains(&entry.key) {
                    continue;
                }
                let full_dest = out_root.join(&entry.dest_rel);
                if full_dest.is_file() {
                    seen_keys.insert(entry.key.clone());
                    entries.push(entry);
                }
            }
        }
    }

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
    decisions: Option<&ReviewDecisions>,
) -> Option<CheckpointInfo> {
    let loaded = load_valid_checkpoint(out_root)?;
    let config_matches = match decisions {
        Some(d) => !loaded.config_hash.is_empty() && loaded.config_hash == compute_config_hash(d),
        None => true,
    };

    Some(CheckpointInfo {
        completed_count: loaded.entries.len() as u64,
        config_matches,
        created_unix: loaded.created_unix,
    })
}

pub fn remove_checkpoint(out_root: &Path) {
    let _ = fs::remove_file(checkpoint_path(out_root));
}

pub struct CheckpointWriter {
    file: Mutex<File>,
}

impl CheckpointWriter {
    /// Creates or rewrites `.takeout-studio-checkpoint.jsonl` with a fresh header
    /// and any verified resumed entries, then keeps the handle open for line-by-line appends.
    pub fn open_with_seed(
        out_root: &Path,
        config_hash: &str,
        seed_entries: &[DoneEntry],
    ) -> io::Result<Self> {
        let path = checkpoint_path(out_root);
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&path)?;

        {
            let mut writer = BufWriter::new(&file);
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

        Ok(Self {
            file: Mutex::new(file),
        })
    }

    /// Appends a single completed job atomically as one JSONL line.
    pub fn record(
        &self,
        key: &str,
        out_root: &Path,
        dest: &Path,
        metadata_written: bool,
        hardlinks: u64,
    ) {
        let dest_rel = dest
            .strip_prefix(out_root)
            .unwrap_or(dest)
            .to_string_lossy()
            .replace('\\', "/");

        let rec = CheckpointRecord::Done(DoneEntry {
            key: key.to_string(),
            dest_rel,
            metadata_written,
            hardlinks,
        });

        let Ok(mut line) = serde_json::to_string(&rec) else {
            return;
        };
        line.push('\n');

        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
        }
    }
}