use crate::archive::{self, EntrySource, ZipCache};
use crate::dates;
use crate::dedup;
use crate::matcher::DetailedMatch;
use crate::models::ScanSummary;
use crate::processor;
use rayon::prelude::*;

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
/// using the shared source classifier and O(1) sidecar index.
pub fn scan_sources(paths: &[String]) -> Result<ScanSummary, String> {
    let mut collected = archive::collect_sources(paths, true, true)?;
    let is_zip_archive = collected.contains_archive;
    let source_mode = collected.source_mode.clone();
    let tgz_audits = std::mem::take(&mut collected.tgz_audits);

    let (_, source_label) = archive::format_source_label(
        paths,
        collected.folder_count,
        collected.zip_count,
        collected.tgz_count,
    );

    let classified = processor::classify_sources(collected, true);
    let sidecars = &classified.sidecars;

    let audits: Vec<ItemAudit> = classified
        .media_entries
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

            match sidecars.match_media(&entry.logical_path) {
                DetailedMatch::Matched(json_logical) => {
                    let json_raw = sidecars
                        .read_sidecar(&json_logical, entry.source_id, cache)
                        .ok()
                        .flatten();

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

    let duplicate_files = dedup::find_duplicates_entries(&classified.media_entries);

    Ok(ScanSummary {
        source_path: source_label,
        source_paths: paths.to_vec(),
        is_zip_archive,
        source_mode,
        total_bytes: classified.total_bytes,
        photos_found: classified.photos_found,
        videos_found: classified.videos_found,
        json_sidecars: classified.json_sidecars,
        albums_found: classified.album_dirs.len() as u64,
        ignored_files: classified.ignored_files,
        ready_to_process,
        missing_dates: missing_files.len() as u64,
        possible_duplicates: duplicate_files.len() as u64,
        ambiguous_matches: ambiguous_files.len() as u64,
        trash_files_found: classified.trash_files.len() as u64,
        existing_exif_count: existing_exif_files.len() as u64,
        corrupted_files_found: corrupted_files.len() as u64,
        suspicious_dates_found: suspicious_date_files.len() as u64,
        wrong_extensions_found: wrong_extension_files.len() as u64,
        missing_files,
        duplicate_files,
        ambiguous_files,
        trash_files: classified.trash_files,
        existing_exif_files,
        corrupted_files,
        suspicious_date_files,
        wrong_extension_files,
        scan_warnings: classified.scan_warnings,
    })
}
