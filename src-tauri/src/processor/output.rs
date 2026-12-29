use crate::matcher;
use crate::models::ReviewDecisions;
use crate::timezone::ResolvedTimestamp;
use chrono::Datelike;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn album_folder_name(logical_path: &Path) -> Option<String> {
    let parent = logical_path.parent()?;
    if parent.as_os_str().is_empty() {
        return None;
    }
    let name = parent.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("photos from ")
        || lower == "google photos"
        || lower == "takeout"
        || matcher::is_in_trash_folder(logical_path)
    {
        return None;
    }
    Some(name.to_string())
}

fn apply_extension_override(file_name: &str, new_ext: Option<&str>) -> String {
    match new_ext {
        Some(ext) => {
            let p = Path::new(file_name);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
            format!("{}.{}", stem, ext)
        }
        None => file_name.to_string(),
    }
}

pub(crate) fn ensure_parent_dir(
    dest: &Path,
    created_dirs: &Mutex<HashSet<PathBuf>>,
) -> io::Result<()> {
    let Some(parent) = dest.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    {
        let guard = created_dirs.lock().unwrap();
        if guard.contains(parent) {
            return Ok(());
        }
    }
    fs::create_dir_all(parent)?;
    created_dirs.lock().unwrap().insert(parent.to_path_buf());
    Ok(())
}

pub(crate) fn reserve_unique_dest(desired: PathBuf, reserved: &Mutex<HashSet<PathBuf>>) -> PathBuf {
    let mut guard = reserved.lock().unwrap();
    if !guard.contains(&desired) && !desired.exists() {
        guard.insert(desired.clone());
        return desired;
    }

    let parent = desired.parent().unwrap_or_else(|| Path::new(""));
    let stem = desired
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = desired.extension().and_then(|e| e.to_str());

    let mut counter: u32 = 1;
    loop {
        let candidate_name = match ext {
            Some(e) => format!("{}_{}.{}", stem, counter, e),
            None => format!("{}_{}", stem, counter),
        };
        let candidate = parent.join(candidate_name);
        if !guard.contains(&candidate) && !candidate.exists() {
            guard.insert(candidate.clone());
            return candidate;
        }
        counter += 1;
    }
}

pub(crate) fn compute_desired_dest(
    logical_path: &Path,
    out_root: &Path,
    ts: Option<&ResolvedTimestamp>,
    decisions: &ReviewDecisions,
    ext_override: Option<&str>,
) -> PathBuf {
    let raw_name = logical_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    let file_name = apply_extension_override(raw_name, ext_override);
    let album_name = album_folder_name(logical_path);

    match decisions.output_mode.as_str() {
        "year_month" => {
            if decisions.album_mode == "keep_separate"
                && let Some(album) = album_name
            {
                return out_root.join("Albums").join(album).join(file_name);
            }
            if let Some(t) = ts {
                out_root
                    .join(format!("{:04}", t.local_dt.year()))
                    .join(format!("{:02}", t.local_dt.month()))
                    .join(file_name)
            } else {
                out_root.join("Unknown Date").join(file_name)
            }
        }
        "flat" => {
            if decisions.album_mode == "keep_separate"
                && let Some(album) = album_name
            {
                return out_root.join("Albums").join(album).join(file_name);
            }
            out_root.join(file_name)
        }
        _ => {
            let mut dest = out_root.join(logical_path);
            if ext_override.is_some() {
                dest.set_file_name(file_name);
            }
            dest
        }
    }
}

#[derive(Clone)]
pub(crate) struct AlbumLink {
    pub(crate) album_name: String,
    pub(crate) logical_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumLinkMethod {
    Hardlink,
    CopyFallback,
}

pub(crate) struct AlbumLinkOutcome {
    pub(crate) total_created: u64,
    pub(crate) failed: Vec<(PathBuf, String)>,
}

pub fn create_album_hardlink(
    primary_dest: &Path,
    album_dest: &Path,
) -> io::Result<AlbumLinkMethod> {
    if fs::hard_link(primary_dest, album_dest).is_ok() {
        return Ok(AlbumLinkMethod::Hardlink);
    }
    fs::copy(primary_dest, album_dest)?;
    Ok(AlbumLinkMethod::CopyFallback)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn materialize_album_links(
    primary_dest: &Path,
    links: &[AlbumLink],
    out_root: &Path,
    decisions: &ReviewDecisions,
    reserved: &Mutex<HashSet<PathBuf>>,
    created_dirs: &Mutex<HashSet<PathBuf>>,
    hardlinks_created: &AtomicU64,
    album_copies_fallback: &AtomicU64,
) -> AlbumLinkOutcome {
    if links.is_empty() {
        return AlbumLinkOutcome {
            total_created: 0,
            failed: Vec::new(),
        };
    }
    let final_file_name = primary_dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");

    let mut total_created = 0u64;
    let mut failed = Vec::new();

    for link in links {
        let desired = if decisions.output_mode == "preserve" {
            let mut d = out_root.join(&link.logical_path);
            d.set_file_name(final_file_name);
            d
        } else {
            out_root
                .join("Albums")
                .join(&link.album_name)
                .join(final_file_name)
        };

        let album_dest = reserve_unique_dest(desired, reserved);
        if let Err(err) = ensure_parent_dir(&album_dest, created_dirs) {
            failed.push((
                album_dest,
                format!("Could not create album folder: {}", err),
            ));
            continue;
        }

        match create_album_hardlink(primary_dest, &album_dest) {
            Ok(AlbumLinkMethod::Hardlink) => {
                hardlinks_created.fetch_add(1, Ordering::Relaxed);
                total_created += 1;
            }
            Ok(AlbumLinkMethod::CopyFallback) => {
                album_copies_fallback.fetch_add(1, Ordering::Relaxed);
                total_created += 1;
            }
            Err(err) => {
                failed.push((album_dest, format!("Album link failed: {}", err)));
            }
        }
    }

    AlbumLinkOutcome {
        total_created,
        failed,
    }
}
