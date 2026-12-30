use crate::archive::{self, EntrySource, ZipCache};
use crate::dates;
use crate::dedup;
use crate::matcher::DetailedMatch;
use crate::models::{ScanProgress, ScanSummary};
use crate::processor;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter};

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

/// Scans sources without UI progress events (used by tests).
pub fn scan_sources(paths: &[String]) -> Result<ScanSummary, String> {
    scan_sources_with_progress(paths, |_| {})
}

/// Scans sources and emits live `scan-progress` events to the frontend.
pub fn scan_sources_with_app(app: &AppHandle, paths: &[String]) -> Result<ScanSummary, String> {
    scan_sources_with_progress(paths, |p| {
        let _ = app.emit("scan-progress", p);
    })
}

pub fn scan_sources_with_progress<F>(
    paths: &[String],
    on_progress: F,
) -> Result<ScanSummary, String>
where
    F: Fn(ScanProgress) + Sync,
{
    on_progress(ScanProgress {
        stage: "Indexing folders & archives".into(),
        current: 0,
        total: 0,
        percent: 0.0,
        detail: "Reading directory trees and ZIP/TGZ tables...".into(),
    });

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

    // Group media indices by source_id so each ZIP central directory is opened ONCE
    let total_media = classified.media_entries.len() as u64;
    let audited_done = AtomicU64::new(0);
    on_progress(ScanProgress {
        stage: "Auditing media & matching sidecars".into(),
        current: 0,
        total: total_media,
        percent: 0.0,
        detail: format!("Checking {total_media} media files..."),
    });

    let mut by_source: HashMap<usize, Vec<usize>> = HashMap::new();
    for (idx, entry) in classified.media_entries.iter().enumerate() {
        by_source.entry(entry.source_id).or_default().push(idx);
    }
    let source_batches: Vec<Vec<usize>> = by_source.into_values().collect();

    let mut indexed_audits: Vec<(usize, ItemAudit)> = source_batches
        .into_par_iter()
        .flat_map_iter(|batch| {
            let mut cache = ZipCache::new();
            let mut out = Vec::with_capacity(batch.len());

            for idx in batch {
                let entry = &classified.media_entries[idx];
                let display = entry.display_path();

                let audit = if entry.size == 0 {
                    ItemAudit {
                        ready: false,
                        ambiguous: None,
                        missing: None,
                        existing_exif: None,
                        corrupted: Some(format!("{} (0 bytes)", display)),
                        suspicious_date: None,
                        wrong_extension: None,
                    }
                } else {
                    let (wrong_extension, has_exif_if_missing, unreadable) = match &entry.source {
                        EntrySource::Tgz {
                            tgz_path,
                            entry_index,
                            ..
                        } => match tgz_audits.get(&(tgz_path.clone(), *entry_index)) {
                            Some(a) => (a.wrong_extension.clone(), a.has_exif_date, a.unreadable),
                            None => (None, false, true),
                        },
                        _ => match entry.read_prefix(65_536, &mut cache) {
                            Ok(h) if !h.is_empty() => {
                                let wrong =
                                    archive::detect_wrong_extension(&entry.logical_path, &h).map(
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
                        ItemAudit {
                            ready: false,
                            ambiguous: None,
                            missing: None,
                            existing_exif: None,
                            corrupted: Some(format!("{} (unreadable file)", display)),
                            suspicious_date: None,
                            wrong_extension: None,
                        }
                    } else {
                        match sidecars.match_media(&entry.logical_path) {
                            DetailedMatch::Matched(json_logical) => {
                                let json_raw = sidecars
                                    .read_sidecar(&json_logical, entry.source_id, &mut cache)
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
                    }
                };

                out.push((idx, audit));

                let d = audited_done.fetch_add(1, Ordering::Relaxed) + 1;
                if d.is_multiple_of(500) || d == total_media {
                    on_progress(ScanProgress {
                        stage: "Auditing media & matching sidecars".into(),
                        current: d,
                        total: total_media,
                        percent: if total_media > 0 {
                            (d as f64 / total_media as f64) * 100.0
                        } else {
                            100.0
                        },
                        detail: format!("Audited {d} of {total_media} files"),
                    });
                }
            }

            out
        })
        .collect();

    indexed_audits.sort_unstable_by_key(|(idx, _)| *idx);

    let mut ready_to_process: u64 = 0;
    let mut missing_files: Vec<String> = Vec::new();
    let mut existing_exif_files: Vec<String> = Vec::new();
    let mut ambiguous_files: Vec<String> = Vec::new();
    let mut corrupted_files: Vec<String> = Vec::new();
    let mut suspicious_date_files: Vec<String> = Vec::new();
    let mut wrong_extension_files: Vec<String> = Vec::new();

    for (_, a) in indexed_audits {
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

    let duplicate_files =
        dedup::find_duplicates_entries_with_progress(&classified.media_entries, |done, total| {
            on_progress(ScanProgress {
                stage: "Checking duplicates (BLAKE3)".into(),
                current: done,
                total,
                percent: if total > 0 {
                    (done as f64 / total as f64) * 100.0
                } else {
                    0.0
                },
                detail: format!("Hashing candidate {done} of {total}"),
            });
        });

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
