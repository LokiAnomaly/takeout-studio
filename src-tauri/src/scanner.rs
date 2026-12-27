use crate::archive::{self, ArchiveEntry, ZipCache};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::ScanSummary;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const PHOTO_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "bmp", "tif", "tiff", "dng", "raw",
];
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];

fn is_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| list.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

struct ItemAudit {
    ready: bool,
    ambiguous: Option<String>,
    missing: Option<String>,
    existing_exif: Option<String>,
    corrupted: Option<String>,
    suspicious_date: Option<String>,
    wrong_extension: Option<String>,
}

/// Backward-compatible single-folder entry point.
pub fn scan_directory(root: &str) -> Result<ScanSummary, String> {
    scan_sources(&[root.to_string()])
}

/// Scans one or more extracted folders and/or `.zip` archives with full cross-ZIP sidecar matching.
pub fn scan_sources(paths: &[String]) -> Result<ScanSummary, String> {
    let (all_entries, is_zip_archive) = archive::collect_sources(paths)?;

    let mut total_bytes: u64 = 0;
    let mut photos_found: u64 = 0;
    let mut videos_found: u64 = 0;
    let mut json_sidecars: u64 = 0;
    let mut ignored_files: u64 = 0;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut trash_files: Vec<String> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, ArchiveEntry> = HashMap::new();
    let mut album_dirs: HashSet<PathBuf> = HashSet::new();

    for entry in all_entries {
        total_bytes += entry.size;

        let is_photo = is_ext(&entry.logical_path, PHOTO_EXTS);
        let is_video = !is_photo && is_ext(&entry.logical_path, VIDEO_EXTS);

        if is_photo || is_video {
            if matcher::is_in_trash_folder(&entry.logical_path) {
                trash_files.push(entry.display_path());
                continue;
            }

            if is_photo {
                photos_found += 1;
                if let Some(parent) = entry.logical_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let folder_name = parent
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or_default();
                        let lower = folder_name.to_ascii_lowercase();
                        if !lower.starts_with("photos from ")
                            && lower != "google photos"
                            && lower != "takeout"
                        {
                            album_dirs.insert(parent.to_path_buf());
                        }
                    }
                }
            } else {
                videos_found += 1;
            }

            media_entries.push(entry);
        } else if entry
            .logical_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            json_sidecars += 1;
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup.insert(entry.logical_path.clone(), entry);
        } else {
            ignored_files += 1;
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);

    // Parallel audit: sidecar matching, magic-byte extension check, corruption check,
    // suspicious date check, and pure-Rust EXIF header check.
    let audits: Vec<ItemAudit> = media_entries
        .par_iter()
        .map_init(ZipCache::new, |cache, entry| {
            let display = entry.display_path();

            if entry.size == 0 {
                return ItemAudit {
                    ready: false,
                    ambiguous: None,
                    missing: None,
                    existing_exif: None,
                    corrupted: Some(format!("{} (0 bytes)", display)),
                    suspicious_date: None,
                    wrong_extension: None,
                };
            }

            let header = match entry.read_prefix(65_536, cache) {
                Ok(h) if !h.is_empty() => h,
                _ => {
                    return ItemAudit {
                        ready: false,
                        ambiguous: None,
                        missing: None,
                        existing_exif: None,
                        corrupted: Some(format!("{} (unreadable file)", display)),
                        suspicious_date: None,
                        wrong_extension: None,
                    };
                }
            };

            let wrong_extension =
                archive::detect_wrong_extension(&entry.logical_path, &header).map(|detected| {
                    let declared = entry
                        .logical_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("?");
                    format!("{} (.{} → .{})", display, declared, detected)
                });

            match matcher::match_sidecar_detailed(
                &entry.logical_path,
                &json_logical_set,
                &dir_index,
            ) {
                DetailedMatch::Matched(json_logical) => {
                    let suspicious_date = json_lookup
                        .get(&json_logical)
                        .and_then(|je| je.read_to_string(cache).ok())
                        .and_then(|raw| dates::extract_sidecar_timestamp(&raw))
                        .and_then(dates::check_suspicious_unix_timestamp)
                        .map(|reason| format!("{} ({})", display, reason));

                    ItemAudit {
                        ready: true,
                        ambiguous: None,
                        missing: None,
                        existing_exif: None,
                        corrupted: None,
                        suspicious_date,
                        wrong_extension,
                    }
                }
                DetailedMatch::Ambiguous(_) => ItemAudit {
                    ready: false,
                    ambiguous: Some(display),
                    missing: None,
                    existing_exif: None,
                    corrupted: None,
                    suspicious_date: None,
                    wrong_extension,
                },
                DetailedMatch::Missing => {
                    let has_exif = is_ext(&entry.logical_path, PHOTO_EXTS)
                        && dates::has_embedded_exif_date_from_bytes(&header);
                    ItemAudit {
                        ready: false,
                        ambiguous: None,
                        missing: Some(display.clone()),
                        existing_exif: if has_exif { Some(display) } else { None },
                        corrupted: None,
                        suspicious_date: None,
                        wrong_extension,
                    }
                }
            }
        })
        .collect();

    let mut ready_to_process: u64 = 0;
    let mut missing_files: Vec<String> = Vec::new();
    let mut existing_exif_files: Vec<String> = Vec::new();
    let mut ambiguous_files: Vec<String> = Vec::new();
    let mut corrupted_files: Vec<String> = Vec::new();
    let mut suspicious_date_files: Vec<String> = Vec::new();
    let mut wrong_extension_files: Vec<String> = Vec::new();

    for a in audits {
        if a.ready {
            ready_to_process += 1;
        }
        if let Some(p) = a.ambiguous {
            ambiguous_files.push(p);
        }
        if let Some(p) = a.missing {
            missing_files.push(p);
        }
        if let Some(p) = a.existing_exif {
            existing_exif_files.push(p);
        }
        if let Some(p) = a.corrupted {
            corrupted_files.push(p);
        }
        if let Some(p) = a.suspicious_date {
            suspicious_date_files.push(p);
        }
        if let Some(p) = a.wrong_extension {
            wrong_extension_files.push(p);
        }
    }

    let duplicate_files = dedup::find_duplicates_entries(&media_entries);

    let source_label = if paths.len() == 1 {
        paths[0].clone()
    } else {
        format!("{} ZIP archives selected", paths.len())
    };

    Ok(ScanSummary {
        source_path: source_label,
        source_paths: paths.to_vec(),
        is_zip_archive,
        total_bytes,
        photos_found,
        videos_found,
        json_sidecars,
        albums_found: album_dirs.len() as u64,
        ignored_files,
        ready_to_process,
        missing_dates: missing_files.len() as u64,
        possible_duplicates: duplicate_files.len() as u64,
        ambiguous_matches: ambiguous_files.len() as u64,
        trash_files_found: trash_files.len() as u64,
        existing_exif_count: existing_exif_files.len() as u64,
        corrupted_files_found: corrupted_files.len() as u64,
        suspicious_dates_found: suspicious_date_files.len() as u64,
        wrong_extensions_found: wrong_extension_files.len() as u64,
        missing_files,
        duplicate_files,
        ambiguous_files,
        trash_files,
        existing_exif_files,
        corrupted_files,
        suspicious_date_files,
        wrong_extension_files,
    })
}