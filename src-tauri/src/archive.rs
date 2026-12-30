use crate::dates;
use crate::models::ScanWarning;
use flate2::read::GzDecoder;
use jwalk::WalkDir;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tar::Archive as TarArchive;
use zip::ZipArchive;

const IO_BUF_CAPACITY: usize = 256 * 1024;
pub const MAX_JSON_SIDECAR_BYTES: u64 = 2 * 1024 * 1024; // 2 MB cap per JSON sidecar
const MAX_TOTAL_PRELOADED_JSON_BYTES: u64 = 128 * 1024 * 1024; // 128 MB cumulative TGZ JSON budget
const HEADER_AUDIT_BYTES: usize = 65_536;
pub const TEMP_PART_PREFIX: &str = ".ts-part-";
static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

pub const PHOTO_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "avif", "jxl", "gif", "bmp", "tif", "tiff",
    "dng", "raw", "cr2", "nef", "arw", "orf", "rw2", "mp",
];
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn is_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| list.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_photo_path(path: &Path) -> bool {
    is_ext(path, PHOTO_EXTS)
}

pub fn is_video_path(path: &Path) -> bool {
    is_ext(path, VIDEO_EXTS)
}

pub fn is_media_path(path: &Path) -> bool {
    is_photo_path(path) || is_video_path(path)
}

pub fn is_json_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false)
}

/// Returns true if a path contains CR, LF, or NUL characters that could break
/// line-delimited tool invocations (such as ExifTool `-@ -`) or OS path APIs.
pub fn has_unsafe_path_chars(path: &Path) -> bool {
    path.to_string_lossy()
        .chars()
        .any(|c| matches!(c, '\r' | '\n' | '\0'))
}

/// Returns true if a relative archive path contains Windows drive/ADS colons (`:`)
/// or reserved device names (`CON`, `NUL`, `COM1`, `LPT1`, etc.).
pub fn has_unsafe_archive_component(path: &Path) -> bool {
    for comp in path.components() {
        let Component::Normal(os) = comp else {
            return true;
        };
        let Some(s) = os.to_str() else {
            return true;
        };
        if s.contains(':') || s.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
            return true;
        }
        let stem = s.split('.').next().unwrap_or(s).trim_end();
        if WINDOWS_RESERVED_NAMES
            .iter()
            .any(|r| stem.eq_ignore_ascii_case(r))
        {
            return true;
        }
    }
    false
}

/// Builds a short, same-directory temporary staging path (`.ts-part-<seq>.<ext>`)
/// so near-255-byte filenames never overflow OS path limits while preserving the
/// extension for ExifTool format detection.
pub fn temp_part_path(dest: &Path) -> PathBuf {
    let seq = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    let ext = dest.extension().and_then(|e| e.to_str());
    let part_name = match ext {
        Some(e) if e.len() <= 10 => format!("{}{}.{}", TEMP_PART_PREFIX, seq, e),
        _ => format!("{}{}.tmp", TEMP_PART_PREFIX, seq),
    };
    match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(part_name),
        _ => PathBuf::from(part_name),
    }
}

/// Copies a file to a same-directory `.ts-part-*` staging file, flushes, and atomically
/// renames it to `dest`, deleting the staging file if any step fails.
pub fn atomic_copy_file(src: &Path, dest: &Path) -> io::Result<()> {
    let part = temp_part_path(dest);
    let copy_res = (|| -> io::Result<()> {
        let mut reader = BufReader::with_capacity(IO_BUF_CAPACITY, File::open(src)?);
        let out = File::create(&part)?;
        let mut writer = BufWriter::with_capacity(IO_BUF_CAPACITY, out);
        io::copy(&mut reader, &mut writer)?;
        writer.flush()?;
        Ok(())
    })();

    if let Err(err) = copy_res {
        let _ = fs::remove_file(&part);
        return Err(err);
    }

    if let Err(err) = fs::rename(&part, dest) {
        let _ = fs::remove_file(&part);
        return Err(err);
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub enum EntrySource {
    Disk(PathBuf),
    Zip {
        zip_path: PathBuf,
        entry_name: String,
        entry_index: usize,
    },
    Tgz {
        tgz_path: PathBuf,
        entry_name: String,
        entry_index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Canonical logical path shared across multiple folders, ZIPs, and TGZs.
    pub logical_path: PathBuf,
    pub size: u64,
    /// Index of the top-level user source (`paths[source_id]`) this entry came from.
    pub source_id: usize,
    pub source: EntrySource,
    /// Precomputed full BLAKE3 hash populated during single-pass `.tgz`/`.tar.gz` reading.
    pub precomputed_hash: Option<[u8; 32]>,
}

#[derive(Debug, Clone)]
pub struct TgzMediaAudit {
    pub wrong_extension: Option<String>,
    pub has_exif_date: bool,
    pub unreadable: bool,
}

pub struct CollectedSources {
    pub entries: Vec<ArchiveEntry>,
    pub contains_archive: bool,
    pub folder_count: usize,
    pub zip_count: usize,
    pub tgz_count: usize,
    pub source_mode: String,
    /// Keyed by `(source_id, logical_path)` so sidecars from separate sources never overwrite each other.
    pub preloaded_jsons: HashMap<(usize, PathBuf), String>,
    pub tgz_audits: HashMap<(PathBuf, usize), TgzMediaAudit>,
    pub scan_warnings: Vec<ScanWarning>,
}

pub type ZipCache = HashMap<PathBuf, ZipArchive<BufReader<File>>>;

impl ArchiveEntry {
    pub fn display_path(&self) -> String {
        match &self.source {
            EntrySource::Disk(p) => p.to_string_lossy().into_owned(),
            EntrySource::Zip {
                zip_path,
                entry_name,
                ..
            } => {
                let name = zip_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("archive.zip");
                format!("{} :: {}", name, entry_name)
            }
            EntrySource::Tgz {
                tgz_path,
                entry_name,
                ..
            } => {
                let name = tgz_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("archive.tgz");
                format!("{} :: {}", name, entry_name)
            }
        }
    }

    /// Source-qualified identity distinguishing entries with identical logical paths
    /// across separate source folders or archives.
    pub fn unique_source_tag(&self) -> String {
        match &self.source {
            EntrySource::Disk(p) => p.to_string_lossy().replace('\\', "/"),
            EntrySource::Zip {
                zip_path,
                entry_name,
                entry_index,
            } => format!(
                "zip:{}#{}::{}",
                zip_path.to_string_lossy().replace('\\', "/"),
                entry_index,
                entry_name
            ),
            EntrySource::Tgz {
                tgz_path,
                entry_name,
                entry_index,
            } => format!(
                "tgz:{}#{}::{}",
                tgz_path.to_string_lossy().replace('\\', "/"),
                entry_index,
                entry_name
            ),
        }
    }

    pub fn read_prefix(&self, max_bytes: usize, cache: &mut ZipCache) -> io::Result<Vec<u8>> {
        match &self.source {
            EntrySource::Disk(p) => {
                let mut f = File::open(p)?;
                let cap = max_bytes.min(self.size as usize);
                let mut buf = vec![0u8; cap];
                let mut total = 0;
                while total < cap {
                    let n = f.read(&mut buf[total..])?;
                    if n == 0 {
                        break;
                    }
                    total += n;
                }
                buf.truncate(total);
                Ok(buf)
            }
            EntrySource::Zip {
                zip_path,
                entry_index,
                ..
            } => {
                let archive = get_or_open_zip(cache, zip_path)?;
                let mut entry = archive
                    .by_index(*entry_index)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                let cap = max_bytes.min(self.size as usize);
                let mut buf = vec![0u8; cap];
                let mut total = 0;
                while total < cap {
                    let n = entry.read(&mut buf[total..])?;
                    if n == 0 {
                        break;
                    }
                    total += n;
                }
                buf.truncate(total);
                Ok(buf)
            }
            EntrySource::Tgz { .. } => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Random prefix read is not used on sequential TGZ entries",
            )),
        }
    }

    /// Reads a JSON sidecar up to `MAX_JSON_SIDECAR_BYTES` (2 MB) across Disk and ZIP sources.
    pub fn read_to_string(&self, cache: &mut ZipCache) -> io::Result<String> {
        if self.size > MAX_JSON_SIDECAR_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "JSON sidecar exceeds 2 MB safety limit ({} bytes)",
                    self.size
                ),
            ));
        }

        let mut buf = Vec::new();
        match &self.source {
            EntrySource::Disk(p) => {
                let file = File::open(p)?;
                let limit = MAX_JSON_SIDECAR_BYTES + 1;
                file.take(limit).read_to_end(&mut buf)?;
            }
            EntrySource::Zip {
                zip_path,
                entry_index,
                ..
            } => {
                let archive = get_or_open_zip(cache, zip_path)?;
                let entry = archive
                    .by_index(*entry_index)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                let limit = MAX_JSON_SIDECAR_BYTES + 1;
                entry.take(limit).read_to_end(&mut buf)?;
            }
            EntrySource::Tgz { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "TGZ JSON sidecars are served from preloaded_jsons",
                ));
            }
        }

        if buf.len() as u64 > MAX_JSON_SIDECAR_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "JSON sidecar exceeds 2 MB safety limit",
            ));
        }

        String::from_utf8(buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn hash_full(&self, cache: &mut ZipCache) -> Option<[u8; 32]> {
        if let Some(h) = self.precomputed_hash {
            return Some(h);
        }

        let mut hasher = blake3::Hasher::new();
        let mut buf = [0u8; 131_072];

        match &self.source {
            EntrySource::Disk(p) => {
                let file = File::open(p).ok()?;
                let mut reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
                loop {
                    let n = reader.read(&mut buf).ok()?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                }
            }
            EntrySource::Zip {
                zip_path,
                entry_index,
                ..
            } => {
                let archive = get_or_open_zip(cache, zip_path).ok()?;
                let mut entry = archive.by_index(*entry_index).ok()?;
                loop {
                    let n = entry.read(&mut buf).ok()?;
                    if n == 0 {
                        break;
                    }
                    hasher.update(&buf[..n]);
                }
            }
            EntrySource::Tgz { .. } => return None,
        }

        Some(*hasher.finalize().as_bytes())
    }

    /// Single-pass atomic ZIP extraction: writes to a `.ts-part-*` staging file,
    /// flushes, and atomically renames to `dest` on success (removing `.ts-part-*` on error).
    pub fn stream_zip_with_header<F>(
        &self,
        header_bytes: usize,
        cache: &mut ZipCache,
        prepare_dest: F,
    ) -> io::Result<(PathBuf, Vec<u8>)>
    where
        F: FnOnce(&[u8]) -> io::Result<PathBuf>,
    {
        match &self.source {
            EntrySource::Zip {
                zip_path,
                entry_index,
                ..
            } => {
                let archive = get_or_open_zip(cache, zip_path)?;
                let mut entry = archive
                    .by_index(*entry_index)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

                let cap = header_bytes.min(self.size as usize);
                let mut header = vec![0u8; cap];
                let mut total = 0;
                while total < cap {
                    let n = entry.read(&mut header[total..])?;
                    if n == 0 {
                        break;
                    }
                    total += n;
                }
                header.truncate(total);

                if header.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Empty or unreadable ZIP entry",
                    ));
                }

                let dest = prepare_dest(&header)?;
                let part = temp_part_path(&dest);

                let write_res = (|| -> io::Result<()> {
                    let out_file = File::create(&part)?;
                    let mut writer = BufWriter::with_capacity(IO_BUF_CAPACITY, out_file);
                    writer.write_all(&header)?;
                    io::copy(&mut entry, &mut writer)?;
                    writer.flush()?;
                    Ok(())
                })();

                if let Err(err) = write_res {
                    let _ = fs::remove_file(&part);
                    return Err(err);
                }

                if let Err(err) = fs::rename(&part, &dest) {
                    let _ = fs::remove_file(&part);
                    return Err(err);
                }

                Ok((dest, header))
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stream_zip_with_header called on a non-ZIP entry",
            )),
        }
    }
}

/// Streams a single already-open `tar::Entry` to a `.ts-part-*` staging file,
/// flushes, and atomically renames to `dest` on success (removing `.ts-part-*` on error).
pub fn stream_tar_entry_with_header<R: Read, F>(
    entry: &mut tar::Entry<'_, R>,
    entry_size: u64,
    header_bytes: usize,
    prepare_dest: F,
) -> io::Result<(PathBuf, Vec<u8>)>
where
    F: FnOnce(&[u8]) -> io::Result<PathBuf>,
{
    let cap = header_bytes.min(entry_size as usize);
    let mut header = vec![0u8; cap];
    let mut total = 0;
    while total < cap {
        let n = entry.read(&mut header[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    header.truncate(total);

    if header.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Empty or unreadable TGZ entry",
        ));
    }

    let dest = prepare_dest(&header)?;
    let part = temp_part_path(&dest);

    let write_res = (|| -> io::Result<()> {
        let out_file = File::create(&part)?;
        let mut writer = BufWriter::with_capacity(IO_BUF_CAPACITY, out_file);
        writer.write_all(&header)?;
        io::copy(entry, &mut writer)?;
        writer.flush()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&part);
        return Err(err);
    }

    if let Err(err) = fs::rename(&part, &dest) {
        let _ = fs::remove_file(&part);
        return Err(err);
    }

    Ok((dest, header))
}

fn get_or_open_zip<'a>(
    cache: &'a mut ZipCache,
    zip_path: &Path,
) -> io::Result<&'a mut ZipArchive<BufReader<File>>> {
    if !cache.contains_key(zip_path) {
        let file = File::open(zip_path)?;
        let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
        let archive = ZipArchive::new(reader)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        cache.insert(zip_path.to_path_buf(), archive);
    }
    Ok(cache.get_mut(zip_path).unwrap())
}

pub fn is_zip_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false)
}

/// Returns true for macOS filesystem / archive metadata artifacts that should never be
/// treated as user media or sidecars (`.DS_Store`, `._*` AppleDouble files, `__MACOSX/`).
pub fn is_macos_metadata_artifact(path: &Path) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && (name == ".DS_Store" || name.starts_with("._"))
    {
        return true;
    }
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .map(|s| s == "__MACOSX")
            .unwrap_or(false)
    })
}

pub fn is_tgz_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .unwrap_or_default();
    lower.ends_with(".tgz") || lower.ends_with(".tar.gz")
}

/// Guards against Tar Slip (`..`, absolute roots, Windows prefixes), control characters
/// (`\r`, `\n`, `\0`), drive colons (`:`), and Windows reserved device names.
pub fn sanitize_tar_path(raw: &Path) -> Option<PathBuf> {
    if has_unsafe_path_chars(raw) {
        return None;
    }
    let mut clean = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Normal(c) => clean.push(c),
            Component::CurDir => continue,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() || has_unsafe_archive_component(&clean) {
        None
    } else {
        Some(clean)
    }
}

/// Normalizes logical paths across multiple folders (e.g., `Takeout`, `Takeout 2`,
/// `Takeout/Google Photos`), `.zip`, and `.tgz` archives into a unified namespace
/// (`Takeout/Google Photos/...`) so cross-source JSON matching works seamlessly.
pub fn normalize_logical_path(rel: &Path, root_folder_name: Option<&str>) -> PathBuf {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => os.to_str().map(|s| s.to_string()),
            _ => None,
        })
        .collect();

    if parts.is_empty() {
        return rel.to_path_buf();
    }

    if let Some(gp_idx) = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("google photos"))
    {
        let mut out = PathBuf::from("Takeout").join("Google Photos");
        for part in &parts[gp_idx + 1..] {
            out.push(part);
        }
        return out;
    }

    if let Some(takeout_idx) = parts.iter().position(|p| p.eq_ignore_ascii_case("takeout")) {
        let mut out = PathBuf::from("Takeout");
        for part in &parts[takeout_idx + 1..] {
            out.push(part);
        }
        return out;
    }

    if let Some(root_name) = root_folder_name {
        if root_name.eq_ignore_ascii_case("google photos") {
            let mut out = PathBuf::from("Takeout").join("Google Photos");
            for part in &parts {
                out.push(part);
            }
            return out;
        }
        if root_name.eq_ignore_ascii_case("takeout") {
            let mut out = PathBuf::from("Takeout");
            for part in &parts {
                out.push(part);
            }
            return out;
        }
    }

    rel.to_path_buf()
}

pub fn format_source_label(
    paths: &[String],
    folder_count: usize,
    zip_count: usize,
    tgz_count: usize,
) -> (String, String) {
    if paths.len() == 1 {
        let mode = if folder_count == 1 {
            "folder"
        } else if zip_count == 1 {
            "zip"
        } else {
            "tgz"
        };
        return (mode.to_string(), paths[0].clone());
    }

    if folder_count == paths.len() {
        return (
            "multi_folder".to_string(),
            format!("{} folders selected", folder_count),
        );
    }
    if zip_count == paths.len() {
        return (
            "multi_zip".to_string(),
            format!("{} ZIP archives selected", zip_count),
        );
    }
    if tgz_count == paths.len() {
        return (
            "multi_tgz".to_string(),
            format!("{} TGZ archives selected", tgz_count),
        );
    }

    let mut parts: Vec<String> = Vec::new();
    if folder_count > 0 {
        parts.push(format!(
            "{} {}",
            folder_count,
            if folder_count == 1 {
                "folder"
            } else {
                "folders"
            }
        ));
    }
    if zip_count > 0 {
        parts.push(format!("{} ZIP", zip_count));
    }
    if tgz_count > 0 {
        parts.push(format!("{} TGZ", tgz_count));
    }
    (
        "mixed".to_string(),
        format!("{} sources ({})", paths.len(), parts.join(", ")),
    )
}

/// Collects all entries across one or more folders, `.zip`, and/or `.tgz`/`.tar.gz` archives.
/// Unreadable or unsafe folder/archive entries are recorded in `scan_warnings` rather than silently omitted.
pub fn collect_sources(
    paths: &[String],
    compute_audits: bool,
    compute_tgz_hashes: bool,
) -> Result<CollectedSources, String> {
    if paths.is_empty() {
        return Err("No source folder or archive selected.".into());
    }

    let mut entries: Vec<ArchiveEntry> = Vec::new();
    let mut preloaded_jsons: HashMap<(usize, PathBuf), String> = HashMap::new();
    let mut preloaded_json_bytes: u64 = 0;
    let mut json_budget_warned = false;
    let mut tgz_audits: HashMap<(PathBuf, usize), TgzMediaAudit> = HashMap::new();
    let mut scan_warnings: Vec<ScanWarning> = Vec::new();

    let mut folder_count = 0usize;
    let mut zip_count = 0usize;
    let mut tgz_count = 0usize;

    for (source_id, raw) in paths.iter().enumerate() {
        let path = Path::new(raw);
        if !path.exists() {
            return Err(format!("Source path does not exist: {}", raw));
        }

        if path.is_dir() {
            folder_count += 1;
            let root_name = path.file_name().and_then(|n| n.to_str());
            for entry_res in WalkDir::new(path) {
                let entry = match entry_res {
                    Ok(e) => e,
                    Err(err) => {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: err.path().map(|p| p.to_string_lossy().into_owned()),
                            reason: format!("Could not read directory entry: {}", err),
                        });
                        continue;
                    }
                };
                if entry.file_type().is_symlink() {
                    scan_warnings.push(ScanWarning {
                        source: raw.clone(),
                        entry: Some(entry.path().to_string_lossy().into_owned()),
                        reason: "Skipped symbolic link in source directory".into(),
                    });
                    continue;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let full_path = entry.path();
                let rel = full_path.strip_prefix(path).unwrap_or(&full_path);
                if has_unsafe_path_chars(&full_path)
                    || has_unsafe_path_chars(rel)
                    || is_macos_metadata_artifact(rel)
                {
                    continue;
                }
                let size = match entry.metadata() {
                    Ok(m) => m.len(),
                    Err(err) => {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: Some(full_path.to_string_lossy().into_owned()),
                            reason: format!("Could not read file metadata: {}", err),
                        });
                        continue;
                    }
                };
                let logical_path = normalize_logical_path(rel, root_name);
                entries.push(ArchiveEntry {
                    logical_path,
                    size,
                    source_id,
                    source: EntrySource::Disk(full_path),
                    precomputed_hash: None,
                });
            }
        } else if is_zip_file(path) {
            zip_count += 1;
            let file = File::open(path).map_err(|e| format!("Cannot open ZIP '{}': {}", raw, e))?;
            let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
            let mut archive = ZipArchive::new(reader)
                .map_err(|e| format!("Invalid or corrupted ZIP '{}': {}", raw, e))?;

            for i in 0..archive.len() {
                let zf = match archive.by_index(i) {
                    Ok(f) => f,
                    Err(err) => {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: Some(format!("ZIP entry #{}", i)),
                            reason: format!("Could not read ZIP entry: {}", err),
                        });
                        continue;
                    }
                };
                if zf.is_dir() {
                    continue;
                }
                let entry_name = zf.name().to_string();
                if entry_name.chars().any(|c| matches!(c, '\r' | '\n' | '\0')) {
                    scan_warnings.push(ScanWarning {
                        source: raw.clone(),
                        entry: Some(format!("ZIP entry #{}", i)),
                        reason: "Skipped ZIP entry containing unsafe control characters".into(),
                    });
                    continue;
                }
                let safe_rel = match zf.enclosed_name() {
                    Some(p) => p,
                    None => {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: Some(entry_name),
                            reason: "Skipped ZIP entry with unsafe path traversal".into(),
                        });
                        continue;
                    }
                };
                if is_macos_metadata_artifact(&safe_rel) {
                    continue;
                }
                if has_unsafe_path_chars(&safe_rel) || has_unsafe_archive_component(&safe_rel) {
                    scan_warnings.push(ScanWarning {
                        source: raw.clone(),
                        entry: Some(entry_name),
                        reason:
                            "Skipped ZIP entry with unsafe path component (colon or reserved name)"
                                .into(),
                    });
                    continue;
                }
                let logical_path = normalize_logical_path(&safe_rel, None);
                let size = zf.size();
                entries.push(ArchiveEntry {
                    logical_path,
                    size,
                    source_id,
                    source: EntrySource::Zip {
                        zip_path: path.to_path_buf(),
                        entry_name,
                        entry_index: i,
                    },
                    precomputed_hash: None,
                });
            }
        } else if is_tgz_file(path) {
            tgz_count += 1;
            let file = File::open(path).map_err(|e| format!("Cannot open TGZ '{}': {}", raw, e))?;
            let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
            let gz = GzDecoder::new(reader);
            let mut archive = TarArchive::new(gz);
            let tar_entries = archive
                .entries()
                .map_err(|e| format!("Invalid or corrupted TGZ '{}': {}", raw, e))?;

            let mut header_buf = Vec::with_capacity(HEADER_AUDIT_BYTES);
            let mut chunk_buf = [0u8; 131_072];

            for (entry_index, entry_res) in tar_entries.enumerate() {
                let mut tar_entry =
                    entry_res.map_err(|e| format!("Corrupted entry in TGZ '{}': {}", raw, e))?;
                if !tar_entry.header().entry_type().is_file() {
                    continue;
                }

                let raw_path = match tar_entry.path() {
                    Ok(p) => p.into_owned(),
                    Err(err) => {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: Some(format!("TGZ entry #{}", entry_index)),
                            reason: format!("Could not read TGZ entry path: {}", err),
                        });
                        continue;
                    }
                };
                let Some(safe_rel) = sanitize_tar_path(&raw_path) else {
                    scan_warnings.push(ScanWarning {
                        source: raw.clone(),
                        entry: Some(raw_path.to_string_lossy().into_owned()),
                        reason: "Skipped TGZ entry with unsafe path component (traversal, colon, or reserved name)".into(),
                    });
                    continue;
                };
                if is_macos_metadata_artifact(&safe_rel) {
                    continue;
                }
                let entry_name = raw_path.to_string_lossy().into_owned();
                let logical_path = normalize_logical_path(&safe_rel, None);
                let size = tar_entry.size();

                let mut precomputed_hash: Option<[u8; 32]> = None;

                if is_json_path(&logical_path) {
                    if size > MAX_JSON_SIDECAR_BYTES {
                        scan_warnings.push(ScanWarning {
                            source: raw.clone(),
                            entry: Some(entry_name.clone()),
                            reason: format!(
                                "JSON sidecar exceeds 2 MB preload cap ({} bytes)",
                                size
                            ),
                        });
                    } else if preloaded_json_bytes.saturating_add(size)
                        > MAX_TOTAL_PRELOADED_JSON_BYTES
                    {
                        if !json_budget_warned {
                            json_budget_warned = true;
                            scan_warnings.push(ScanWarning {
                                source: raw.clone(),
                                entry: Some(entry_name.clone()),
                                reason: "TGZ JSON sidecar memory budget (128 MB) reached; additional TGZ sidecars were not preloaded. Extract the .tgz archive if needed.".into(),
                            });
                        }
                    } else {
                        let mut text = String::new();
                        match tar_entry.read_to_string(&mut text) {
                            Ok(_) => {
                                preloaded_json_bytes =
                                    preloaded_json_bytes.saturating_add(text.len() as u64);
                                preloaded_jsons.insert((source_id, logical_path.clone()), text);
                            }
                            Err(err) => {
                                scan_warnings.push(ScanWarning {
                                    source: raw.clone(),
                                    entry: Some(entry_name.clone()),
                                    reason: format!("Could not read TGZ JSON sidecar: {}", err),
                                });
                            }
                        }
                    }
                } else if is_media_path(&logical_path) && (compute_audits || compute_tgz_hashes) {
                    if size == 0 {
                        if compute_audits {
                            tgz_audits.insert(
                                (path.to_path_buf(), entry_index),
                                TgzMediaAudit {
                                    wrong_extension: None,
                                    has_exif_date: false,
                                    unreadable: false,
                                },
                            );
                        }
                    } else {
                        header_buf.clear();
                        let mut hasher = compute_tgz_hashes.then(blake3::Hasher::new);
                        let mut read_failed = false;
                        let mut bytes_read = 0u64;

                        loop {
                            match tar_entry.read(&mut chunk_buf) {
                                Ok(0) => break,
                                Ok(n) => {
                                    bytes_read += n as u64;
                                    if compute_audits && header_buf.len() < HEADER_AUDIT_BYTES {
                                        let remain = HEADER_AUDIT_BYTES - header_buf.len();
                                        let take = n.min(remain);
                                        header_buf.extend_from_slice(&chunk_buf[..take]);
                                    }
                                    if let Some(h) = hasher.as_mut() {
                                        h.update(&chunk_buf[..n]);
                                    }
                                }
                                Err(_) => {
                                    read_failed = true;
                                    break;
                                }
                            }
                        }

                        if !read_failed && let Some(h) = hasher {
                            precomputed_hash = Some(*h.finalize().as_bytes());
                        }

                        if compute_audits {
                            if read_failed || bytes_read == 0 {
                                tgz_audits.insert(
                                    (path.to_path_buf(), entry_index),
                                    TgzMediaAudit {
                                        wrong_extension: None,
                                        has_exif_date: false,
                                        unreadable: true,
                                    },
                                );
                            } else {
                                let wrong_extension =
                                    detect_wrong_extension(&logical_path, &header_buf).map(
                                        |detected| {
                                            let declared = logical_path
                                                .extension()
                                                .and_then(|e| e.to_str())
                                                .unwrap_or("?");
                                            format!(
                                                "{} :: {} (.{} → .{})",
                                                path.file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("archive.tgz"),
                                                entry_name,
                                                declared,
                                                detected
                                            )
                                        },
                                    );
                                let has_exif_date = is_photo_path(&logical_path)
                                    && dates::has_embedded_exif_date_from_bytes(&header_buf);
                                tgz_audits.insert(
                                    (path.to_path_buf(), entry_index),
                                    TgzMediaAudit {
                                        wrong_extension,
                                        has_exif_date,
                                        unreadable: false,
                                    },
                                );
                            }
                        }
                    }
                }

                entries.push(ArchiveEntry {
                    logical_path,
                    size,
                    source_id,
                    source: EntrySource::Tgz {
                        tgz_path: path.to_path_buf(),
                        entry_name,
                        entry_index,
                    },
                    precomputed_hash,
                });
            }
        } else {
            return Err(format!(
                "Unsupported source '{}'. Select folder(s), .zip, or .tgz/.tar.gz archive(s).",
                raw
            ));
        }
    }

    let (source_mode, _) = format_source_label(paths, folder_count, zip_count, tgz_count);
    let contains_archive = zip_count > 0 || tgz_count > 0;

    Ok(CollectedSources {
        entries,
        contains_archive,
        folder_count,
        zip_count,
        tgz_count,
        source_mode,
        preloaded_jsons,
        tgz_audits,
        scan_warnings,
    })
}

/// Uses file magic bytes (`infer`) to detect mismatched media extensions
/// (e.g., PNG saved as `.jpg`, HEIC saved as `.jpg`, MP4 saved as `.mov`).
pub fn detect_wrong_extension(logical_path: &Path, header: &[u8]) -> Option<&'static str> {
    if header.len() < 12 {
        return None;
    }

    let declared = logical_path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();

    if matches!(
        declared.as_str(),
        "dng" | "raw" | "cr2" | "nef" | "arw" | "orf" | "rw2" | "mp"
    ) {
        return None;
    }

    let kind = infer::get(header)?;
    let detected = kind.extension();

    match detected {
        "jpg" if !matches!(declared.as_str(), "jpg" | "jpeg") => Some("jpg"),
        "png" if declared != "png" => Some("png"),
        "gif" if declared != "gif" => Some("gif"),
        "webp" if declared != "webp" => Some("webp"),
        "heif" if !matches!(declared.as_str(), "heic" | "heif") => Some("heic"),
        "mp4" if !matches!(declared.as_str(), "mp4" | "m4v" | "3gp") => Some("mp4"),
        "mov" if declared != "mov" => Some("mov"),
        "webm" if declared != "webm" => Some("webm"),
        "avi" if declared != "avi" => Some("avi"),
        "mkv" if !matches!(declared.as_str(), "mkv" | "webm") => Some("mkv"),
        _ => None,
    }
}
