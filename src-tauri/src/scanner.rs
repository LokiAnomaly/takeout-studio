use crate::archive::{self, ArchiveEntry, EntrySource, ZipCache};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::ScanSummary;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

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
#[allow(dead_code)]
pub fn scan_directory(root: &str) -> Result<ScanSummary, String> {
    scan_sources(&[root.to_string()])
}

/// Scans one or more folders, `.zip`, and/or `.tgz`/`.tar.gz` archives
/// with cross-source sidecar matching.
pub fn scan_sources(paths: &[String]) -> Result<ScanSummary, String> {
    let collected = archive::collect_sources(paths, true, true)?;
    let is_zip_archive = collected.contains_archive;
    let source_mode = collected.source_mode;
    let preloaded_jsons = collected.preloaded_jsons;
    let tgz_audits = collected.tgz_audits;

    let (_, source_label) = archive::format_source_label(
        paths,
        collected.folder_count,
        collected.zip_count,
        collected.tgz_count,
    );

    let mut total_bytes: u64 = 0;
    let mut photos_found: u64 = 0;
    let mut videos_found: u64 = 0;
    let mut json_sidecars: u64 = 0;
    let mut ignored_files: u64 = 0;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut trash_files: Vec<String> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, Vec<(usize, ArchiveEntry)>> = HashMap::new();
    let mut album_dirs: HashSet<PathBuf> = HashSet::new();

    for entry in collected.entries {
        total_bytes += entry.size;

        let is_photo = archive::is_photo_path(&entry.logical_path);
        let is_video = !is_photo && archive::is_video_path(&entry.logical_path);

        if is_photo || is_video {
            if matcher::is_in_trash_folder(&entry.logical_path) {
                trash_files.push(entry.display_path());
                continue;
            }

            if is_photo {
                photos_found += 1;
                if let Some(parent) = entry.logical_path.parent()
                    && !parent.as_os_str().is_empty()
                {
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
            } else {
                videos_found += 1;
            }

            media_entries.push(entry);
        } else if archive::is_json_path(&entry.logical_path) {
            json_sidecars += 1;
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup
                .entry(entry.logical_path.clone())
                .or_default()
                .push((entry.source_id, entry));
        } else {
            ignored_files += 1;
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);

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

            let (wrong_extension, has_exif_if_missing, unreadable) = match &entry.source {
                EntrySource::Tgz {
                    tgz_path,
                    entry_index,
                    ..
                } => match tgz_audits.get(&(tgz_path.clone(), *entry_index)) {
                    Some(a) => (a.wrong_extension.clone(), a.has_exif_date, a.unreadable),
                    None => (None, false, true),
                },
                _ => match entry.read_prefix(65_536, cache) {
                    Ok(h) if !h.is_empty() => {
                        let wrong = archive::detect_wrong_extension(&entry.logical_path, &h).map(
                            |detected| {
                                let declared = entry
                                    .logical_path
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .unwrap_or("?");
                                format!("{} (.{} → .{})", display, declared, detected)
                            },
                        );
                        let has_exif = archive::is_photo_path(&entry.logical_path)
                            && dates::has_embedded_exif_date_from_bytes(&h);
                        (wrong, has_exif, false)
                    }
                    _ => (None, false, true),
                },
            };

            if unreadable {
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

            match matcher::match_sidecar_detailed(
                &entry.logical_path,
                &json_logical_set,
                &dir_index,
            ) {
                DetailedMatch::Matched(json_logical) => {
                    let json_raw = preloaded_jsons
                        .get(&(entry.source_id, json_logical.clone()))
                        .or_else(|| {
                            preloaded_jsons
                                .iter()
                                .find(|((_, p), _)| p == &json_logical)
                                .map(|(_, v)| v)
                        })
                        .cloned()
                        .or_else(|| {
                            json_lookup.get(&json_logical).and_then(|cands| {
                                cands
                                    .iter()
                                    .find(|(sid, _)| *sid == entry.source_id)
                                    .or_else(|| cands.first())
                                    .and_then(|(_, je)| je.read_to_string(cache).ok())
                            })
                        });

                    let suspicious_date = json_raw
                        .as_deref()
                        .and_then(dates::extract_sidecar_timestamp)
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
                DetailedMatch::Missing => ItemAudit {
                    ready: false,
                    ambiguous: None,
                    missing: Some(display.clone()),
                    existing_exif: if has_exif_if_missing {
                        Some(display)
                    } else {
                        None
                    },
                    corrupted: None,
                    suspicious_date: None,
                    wrong_extension,
                },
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

    Ok(ScanSummary {
        source_path: source_label,
        source_paths: paths.to_vec(),
        is_zip_archive,
        source_mode,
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
        scan_warnings: collected.scan_warnings,
    })
}
