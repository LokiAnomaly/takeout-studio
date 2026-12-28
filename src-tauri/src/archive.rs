use jwalk::WalkDir;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

const IO_BUF_CAPACITY: usize = 256 * 1024; // 256 KB buffered I/O

#[derive(Debug, Clone)]
pub enum EntrySource {
    Disk(PathBuf),
    Zip {
        zip_path: PathBuf,
        entry_name: String,
        entry_index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    /// Normalized logical path relative to the archive/folder root.
    /// Shared across multiple ZIPs so cross-ZIP JSON sidecar matching works seamlessly.
    pub logical_path: PathBuf,
    pub size: u64,
    pub source: EntrySource,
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
                let zip_name = zip_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("archive.zip");
                format!("{} :: {}", zip_name, entry_name)
            }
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
        }
    }

    pub fn read_to_string(&self, cache: &mut ZipCache) -> io::Result<String> {
        match &self.source {
            EntrySource::Disk(p) => fs::read_to_string(p),
            EntrySource::Zip {
                zip_path,
                entry_index,
                ..
            } => {
                let archive = get_or_open_zip(cache, zip_path)?;
                let mut entry = archive
                    .by_index(*entry_index)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                let mut s = String::new();
                entry.read_to_string(&mut s)?;
                Ok(s)
            }
        }
    }

    pub fn hash_full(&self, cache: &mut ZipCache) -> Option<[u8; 32]> {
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
        }

        Some(*hasher.finalize().as_bytes())
    }

    /// Single-pass buffered ZIP extraction:
    /// Opens the ZIP entry once via `by_index`, reads up to `header_bytes` for magic-byte
    /// extension detection & EXIF inspection, resolves the destination via `prepare_dest`,
    /// writes the header + remaining stream to a 256 KB `BufWriter`, and returns `(dest, header)`.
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
                let out_file = File::create(&dest)?;
                let mut writer = BufWriter::with_capacity(IO_BUF_CAPACITY, out_file);
                writer.write_all(&header)?;
                io::copy(&mut entry, &mut writer)?;
                writer.flush()?;

                Ok((dest, header))
            }
            EntrySource::Disk(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "stream_zip_with_header called on a disk entry",
            )),
        }
    }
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

/// Collects all entries across one or more extracted folders and/or `.zip` archives.
/// Returns `(entries, contains_zip)`.
pub fn collect_sources(paths: &[String]) -> Result<(Vec<ArchiveEntry>, bool), String> {
    if paths.is_empty() {
        return Err("No source folder or ZIP archive selected.".into());
    }

    let mut entries: Vec<ArchiveEntry> = Vec::new();
    let mut contains_zip = false;

    for raw in paths {
        let path = Path::new(raw);
        if !path.exists() {
            return Err(format!("Source path does not exist: {}", raw));
        }

        if path.is_dir() {
            for entry in WalkDir::new(path).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let full_path = entry.path();
                let rel = full_path
                    .strip_prefix(path)
                    .unwrap_or(&full_path)
                    .to_path_buf();
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                entries.push(ArchiveEntry {
                    logical_path: rel,
                    size,
                    source: EntrySource::Disk(full_path),
                });
            }
        } else if is_zip_file(path) {
            contains_zip = true;
            let file = File::open(path)
                .map_err(|e| format!("Cannot open ZIP '{}': {}", raw, e))?;
            let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
            let mut archive = ZipArchive::new(reader)
                .map_err(|e| format!("Invalid or corrupted ZIP '{}': {}", raw, e))?;

            for i in 0..archive.len() {
                let zf = match archive.by_index(i) {
                    Ok(f) => f,
                    Err(_) => continue,
                };
                if zf.is_dir() {
                    continue;
                }
                let safe_rel = match zf.enclosed_name() {
                    Some(p) => p,
                    None => continue, // Skip unsafe Zip Slip paths
                };
                let entry_name = zf.name().to_string();
                let size = zf.size();
                entries.push(ArchiveEntry {
                    logical_path: safe_rel,
                    size,
                    source: EntrySource::Zip {
                        zip_path: path.to_path_buf(),
                        entry_name,
                        entry_index: i,
                    },
                });
            }
        } else {
            return Err(format!(
                "Unsupported source '{}'. Select a folder or .zip archive(s).",
                raw
            ));
        }
    }

    Ok((entries, contains_zip))
}

/// Uses file magic bytes (`infer`) to detect mismatched media extensions
/// (e.g., PNG saved as `.jpg`, HEIC saved as `.jpg`, MP4 saved as `.mov`).
/// Returns `Some(correct_extension)` if a real mismatch is detected.
pub fn detect_wrong_extension(logical_path: &Path, header: &[u8]) -> Option<&'static str> {
    if header.len() < 12 {
        return None;
    }

    let declared = logical_path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();

    // Never touch RAW/DNG files since TIFF headers match DNG
    if matches!(declared.as_str(), "dng" | "raw" | "cr2" | "nef" | "arw") {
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