use crate::archive::{self, ArchiveEntry, CollectedSources, ZipCache};
use crate::checkpoint::{self, DoneEntry};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    AlbumMode, AmbiguousRule, DuplicateRule, MissingDateRule, OutputMode, ProcessProgress,
    ReviewDecisions, ScanWarning,
};
use crate::processor::cancel::CancelToken;
use crate::processor::metadata::{ParsedMetadata, parse_sidecar_raw};
use crate::processor::output::{AlbumLink, album_folder_name};
use crate::processor::progress::ProgressSink;
use crate::timezone;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// O(1) source-aware JSON sidecar index shared by scanner and exporter.
pub struct SidecarIndex {
    pub logical_set: HashSet<PathBuf>,
    pub dir_index: HashMap<PathBuf, Vec<PathBuf>>,
    preloaded_by_source: HashMap<(usize, PathBuf), String>,
    preloaded_fallback: HashMap<PathBuf, String>,
    entries_by_path: HashMap<PathBuf, Vec<(usize, ArchiveEntry)>>,
}

impl SidecarIndex {
    pub fn build(
        preloaded_jsons: HashMap<(usize, PathBuf), String>,
        json_entries: Vec<ArchiveEntry>,
    ) -> Self {
        let mut preloaded_fallback: HashMap<PathBuf, String> =
            HashMap::with_capacity(preloaded_jsons.len());
        for ((_, path), raw) in &preloaded_jsons {
            preloaded_fallback
                .entry(path.clone())
                .or_insert_with(|| raw.clone());
        }

        let mut logical_set: HashSet<PathBuf> = HashSet::with_capacity(json_entries.len());
        let mut entries_by_path: HashMap<PathBuf, Vec<(usize, ArchiveEntry)>> = HashMap::new();
        for entry in json_entries {
            logical_set.insert(entry.logical_path.clone());
            entries_by_path
                .entry(entry.logical_path.clone())
                .or_default()
                .push((entry.source_id, entry));
        }

        let dir_index = matcher::build_json_index(&logical_set);
        Self {
            logical_set,
            dir_index,
            preloaded_by_source: preloaded_jsons,
            preloaded_fallback,
            entries_by_path,
        }
    }

    pub fn match_media(&self, logical_path: &Path) -> DetailedMatch {
        matcher::match_sidecar_detailed(logical_path, &self.logical_set, &self.dir_index)
    }

    /// Resolves a sidecar JSON string in O(1), preferring the same `source_id`.
    pub fn read_sidecar(
        &self,
        json_logical: &Path,
        source_id: usize,
        cache: &mut ZipCache,
    ) -> io::Result<Option<String>> {
        if let Some(raw) = self
            .preloaded_by_source
            .get(&(source_id, json_logical.to_path_buf()))
        {
            return Ok(Some(raw.clone()));
        }
        if let Some(raw) = self.preloaded_fallback.get(json_logical) {
            return Ok(Some(raw.clone()));
        }
        let Some(cands) = self.entries_by_path.get(json_logical) else {
            return Ok(None);
        };
        let chosen = cands
            .iter()
            .find(|(sid, _)| *sid == source_id)
            .or_else(|| cands.first());
        match chosen {
            Some((_, je)) => je.read_to_string(cache).map(Some),
            None => Ok(None),
        }
    }
}

pub struct ClassifiedSources {
    pub media_entries: Vec<ArchiveEntry>,
    pub trash_files: Vec<String>,
    pub album_dirs: HashSet<PathBuf>,
    pub sidecars: SidecarIndex,
    pub total_bytes: u64,
    pub photos_found: u64,
    pub videos_found: u64,
    pub json_sidecars: u64,
    pub ignored_files: u64,
    pub scan_warnings: Vec<ScanWarning>,
}

/// Shared source classification used by both `scanner.rs` and `processor/mod.rs`.
pub fn classify_sources(collected: CollectedSources, separate_trash: bool) -> ClassifiedSources {
    let mut total_bytes: u64 = 0;
    let mut photos_found: u64 = 0;
    let mut videos_found: u64 = 0;
    let mut json_sidecars: u64 = 0;
    let mut ignored_files: u64 = 0;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut json_entries: Vec<ArchiveEntry> = Vec::new();
    let mut trash_files: Vec<String> = Vec::new();
    let mut album_dirs: HashSet<PathBuf> = HashSet::new();

    for entry in collected.entries {
        total_bytes += entry.size;

        let is_photo = archive::is_photo_path(&entry.logical_path);
        let is_video = !is_photo && archive::is_video_path(&entry.logical_path);

        if is_photo || is_video {
            if separate_trash && matcher::is_in_trash_folder(&entry.logical_path) {
                trash_files.push(entry.display_path());
                continue;
            }

            if is_photo {
                photos_found += 1;
                if let Some(parent) = entry.logical_path.parent()
                    && !parent.as_os_str().is_empty()
                    && album_folder_name(&entry.logical_path).is_some()
                {
                    album_dirs.insert(parent.to_path_buf());
                }
            } else {
                videos_found += 1;
            }

            media_entries.push(entry);
        } else if archive::is_json_path(&entry.logical_path) {
            json_sidecars += 1;
            json_entries.push(entry);
        } else {
            ignored_files += 1;
        }
    }

    let sidecars = SidecarIndex::build(collected.preloaded_jsons, json_entries);

    ClassifiedSources {
        media_entries,
        trash_files,
        album_dirs,
        sidecars,
        total_bytes,
        photos_found,
        videos_found,
        json_sidecars,
        ignored_files,
        scan_warnings: collected.scan_warnings,
    }
}

#[derive(Clone)]
pub(crate) struct RetryState {
    pub(crate) existing_dest: PathBuf,
    pub(crate) metadata_done: bool,
    pub(crate) metadata_written: bool,
    pub(crate) album_links_done: bool,
}

pub(crate) struct ExportJob {
    pub(crate) entry: ArchiveEntry,
    pub(crate) file_name: String,
    pub(crate) checkpoint_key: String,
    pub(crate) metadata: Option<ParsedMetadata>,
    pub(crate) album_links: Vec<AlbumLink>,
    pub(crate) retry_state: Option<RetryState>,
}

pub(crate) struct ExportPlan {
    pub(crate) jobs: Vec<ExportJob>,
    pub(crate) skipped_count: u64,
    pub(crate) resumed_count: u64,
    pub(crate) warnings: Vec<String>,
}

/// Builds the complete export plan before writing any files:
/// 1. Classifies media/JSON/trash entries via the shared classifier
/// 2. Applies all skip rules before deduplication (prevents C1)
/// 3. Deduplicates (folder-scoped in `keep_separate` / `preserve`, global otherwise) and wires album hardlinks (H1)
/// 4. Parses sidecars in parallel and attaches in-place retry state from the checkpoint (H3)
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_export_plan(
    collected: CollectedSources,
    out_root: &Path,
    decisions: &ReviewDecisions,
    fully_resumed_keys: &HashSet<String>,
    partial_by_key: &HashMap<String, DoneEntry>,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> ExportPlan {
    let classified = classify_sources(collected, decisions.skip_trash);
    let skipped_count = Arc::new(AtomicU64::new(classified.trash_files.len() as u64));
    let resumed_count = Arc::new(AtomicU64::new(0));
    let warnings = Arc::new(Mutex::new(
        classified
            .scan_warnings
            .into_iter()
            .map(|w| format!("{} — {}", w.entry.unwrap_or(w.source), w.reason))
            .collect::<Vec<String>>(),
    ));

    let sidecars = classified.sidecars;

    // 1. Apply ALL remaining skip rules BEFORE deduplication
    let mut eligible_media: Vec<ArchiveEntry> = Vec::with_capacity(classified.media_entries.len());
    let mut eligible_matches: Vec<DetailedMatch> =
        Vec::with_capacity(classified.media_entries.len());

    for entry in classified.media_entries {
        if entry.size == 0 && decisions.skip_corrupted {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if decisions.album_mode == AlbumMode::SkipAlbums
            && album_folder_name(&entry.logical_path).is_some()
        {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        let detailed = sidecars.match_media(&entry.logical_path);
        if matches!(detailed, DetailedMatch::Missing)
            && decisions.missing_date_rule == MissingDateRule::Skip
        {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        eligible_media.push(entry);
        eligible_matches.push(detailed);
    }

    // 2. Deduplication + album-preserving survivor selection
    let use_hardlinks = decisions.album_mode == AlbumMode::Hardlink;
    let need_dedup_groups = decisions.duplicate_rule == DuplicateRule::KeepFirst || use_hardlinks;
    let mut skip_indices: HashSet<usize> = HashSet::new();
    let mut links_by_primary: HashMap<usize, Vec<AlbumLink>> = HashMap::new();

    if need_dedup_groups && !eligible_media.is_empty() {
        sink.emit(ProcessProgress {
            current: 0,
            total: eligible_media.len().max(1) as u64,
            bytes_processed: 0,
            total_bytes: 0,
            percent: 0.0,
            current_file: "Checking byte-exact duplicates (BLAKE3)...".into(),
            stage: "Deduplicating".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        });

        let dedupe_within_folder_only = !use_hardlinks
            && (decisions.album_mode == AlbumMode::KeepSeparate
                || decisions.output_mode == OutputMode::Preserve);

        let pick_best_survivor = |indices: &[usize], prefer_non_album: bool| -> usize {
            *indices
                .iter()
                .max_by_key(|&&i| {
                    let non_album = usize::from(
                        prefer_non_album
                            && album_folder_name(&eligible_media[i].logical_path).is_none(),
                    );
                    let has_match = match &eligible_matches[i] {
                        DetailedMatch::Matched(_) => 2usize,
                        DetailedMatch::Ambiguous(_) => 1usize,
                        DetailedMatch::Missing => 0usize,
                    };
                    (non_album, has_match)
                })
                .unwrap_or(&indices[0])
        };

        let groups = dedup::find_duplicate_groups_with_progress(&eligible_media, |done, total| {
            let pct = if total > 0 {
                (done as f64 / total as f64) * 100.0
            } else {
                0.0
            };
            sink.emit(ProcessProgress {
                current: done,
                total: total.max(1),
                bytes_processed: 0,
                total_bytes: 0,
                percent: pct,
                current_file: format!("Hashing duplicate candidates ({done} / {total})..."),
                stage: "Deduplicating".into(),
                files_per_sec: 0.0,
                mb_per_sec: 0.0,
                eta_seconds: None,
            });
        });

        for group in groups {
            if group.len() < 2 {
                continue;
            }

            if dedupe_within_folder_only {
                let mut by_folder: HashMap<Option<PathBuf>, Vec<usize>> = HashMap::new();
                for idx in group {
                    let parent = eligible_media[idx]
                        .logical_path
                        .parent()
                        .map(|p| p.to_path_buf());
                    by_folder.entry(parent).or_default().push(idx);
                }
                for folder_group in by_folder.into_values() {
                    if folder_group.len() < 2 {
                        continue;
                    }
                    let survivor = pick_best_survivor(&folder_group, false);
                    for idx in folder_group {
                        if idx != survivor {
                            skip_indices.insert(idx);
                        }
                    }
                }
                continue;
            }

            let primary_idx = pick_best_survivor(&group, use_hardlinks);

            let mut seen_albums: HashSet<String> = HashSet::new();
            if use_hardlinks
                && let Some(a) = album_folder_name(&eligible_media[primary_idx].logical_path)
            {
                seen_albums.insert(a);
            }

            for idx in group {
                if idx == primary_idx {
                    continue;
                }
                if use_hardlinks
                    && let Some(album_name) = album_folder_name(&eligible_media[idx].logical_path)
                {
                    if seen_albums.insert(album_name.clone()) {
                        links_by_primary
                            .entry(primary_idx)
                            .or_default()
                            .push(AlbumLink {
                                album_name,
                                logical_path: eligible_media[idx].logical_path.clone(),
                            });
                    }
                    skip_indices.insert(idx);
                    continue;
                }
                if decisions.duplicate_rule == DuplicateRule::KeepFirst {
                    skip_indices.insert(idx);
                }
            }
        }
    }

    // 3. Parallel job preparation & sidecar parsing grouped by source_id
    let prep_total = eligible_media.len().max(1) as u64;
    let prep_done = AtomicU64::new(0);

    sink.emit(ProcessProgress {
        current: 0,
        total: prep_total,
        bytes_processed: 0,
        total_bytes: 0,
        percent: 0.0,
        current_file: "Parsing JSON sidecars & resolving GPS timezones...".into(),
        stage: "Preparing export".into(),
        files_per_sec: 0.0,
        mb_per_sec: 0.0,
        eta_seconds: None,
    });

    // Group by source_id so each ZIP central directory is opened ONCE per source
    let mut by_source: HashMap<usize, Vec<(usize, ArchiveEntry, DetailedMatch)>> = HashMap::new();
    for (idx, (entry, detailed)) in eligible_media.into_iter().zip(eligible_matches).enumerate() {
        by_source
            .entry(entry.source_id)
            .or_default()
            .push((idx, entry, detailed));
    }
    let source_batches: Vec<Vec<(usize, ArchiveEntry, DetailedMatch)>> =
        by_source.into_values().collect();

    let warnings_prep = Arc::clone(&warnings);
    let jobs: Vec<ExportJob> = source_batches
        .into_par_iter()
        .flat_map_iter(|batch| {
            let mut prep_cache = ZipCache::new();
            let mut out = Vec::with_capacity(batch.len());

            for (idx, entry, detailed) in batch {
                if cancel.is_cancelled() {
                    break;
                }

                let d = prep_done.fetch_add(1, Ordering::Relaxed) + 1;
                if d.is_multiple_of(500) || d == prep_total {
                    sink.emit(ProcessProgress {
                        current: d,
                        total: prep_total,
                        bytes_processed: 0,
                        total_bytes: 0,
                        percent: (d as f64 / prep_total as f64) * 100.0,
                        current_file: format!("Prepared {d} of {prep_total} files..."),
                        stage: "Preparing export".into(),
                        files_per_sec: 0.0,
                        mb_per_sec: 0.0,
                        eta_seconds: None,
                    });
                }

                if skip_indices.contains(&idx) {
                    skipped_count.fetch_add(1, Ordering::Relaxed);
                    continue;
                }

                let ckpt_key = checkpoint::entry_key(
                    &entry.unique_source_tag(),
                    &entry.logical_path,
                    entry.size,
                );
                if fully_resumed_keys.contains(&ckpt_key) {
                    resumed_count.fetch_add(1, Ordering::Relaxed);
                    continue;
                }

                let retry_state = partial_by_key.get(&ckpt_key).map(|prev| RetryState {
                    existing_dest: out_root.join(&prev.dest_rel),
                    metadata_done: prev.metadata_done,
                    metadata_written: prev.metadata_written,
                    album_links_done: prev.album_links_done,
                });

                let file_name = entry
                    .logical_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("unknown")
                    .to_string();

                let mut album_links = links_by_primary.get(&idx).cloned().unwrap_or_default();
                if use_hardlinks
                    && decisions.output_mode != OutputMode::Preserve
                    && let Some(self_album) = album_folder_name(&entry.logical_path)
                    && !album_links.iter().any(|l| l.album_name == self_album)
                {
                    album_links.push(AlbumLink {
                        album_name: self_album,
                        logical_path: entry.logical_path.clone(),
                    });
                }

                let read_json =
                    |jl: &Path, source_id: usize, cache: &mut ZipCache| -> Option<String> {
                        match sidecars.read_sidecar(jl, source_id, cache) {
                            Ok(opt) => opt,
                            Err(err) => {
                                warnings_prep.lock().unwrap().push(format!(
                                    "{} — Could not read JSON sidecar: {}",
                                    file_name, err
                                ));
                                None
                            }
                        }
                    };

                let metadata: Option<ParsedMetadata> = match detailed {
                    DetailedMatch::Matched(json_logical) => {
                        match read_json(&json_logical, entry.source_id, &mut prep_cache) {
                            Some(raw) => {
                                match parse_sidecar_raw(&raw, &entry.logical_path, decisions) {
                                    Some(parsed) => Some(parsed),
                                    None => {
                                        warnings_prep.lock().unwrap().push(format!(
                                            "{} — Malformed JSON sidecar could not be parsed",
                                            file_name
                                        ));
                                        None
                                    }
                                }
                            }
                            None => None,
                        }
                    }
                    DetailedMatch::Ambiguous(candidates) => {
                        if decisions.ambiguous_rule == AmbiguousRule::UseFirstMatch {
                            candidates
                                .first()
                                .and_then(|jl| read_json(jl, entry.source_id, &mut prep_cache))
                                .and_then(|raw| {
                                    parse_sidecar_raw(&raw, &entry.logical_path, decisions)
                                })
                        } else {
                            None
                        }
                    }
                    DetailedMatch::Missing => match decisions.missing_date_rule {
                        MissingDateRule::ParseFilename => {
                            dates::parse_date_from_filename(&entry.logical_path).map(|dt| {
                                ParsedMetadata {
                                    timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
                                    gps: None,
                                    description: None,
                                    favorited: false,
                                    people: Vec::new(),
                                    fallback_only: true,
                                }
                            })
                        }
                        MissingDateRule::UseFolderYear => {
                            dates::parse_year_from_folder(&entry.logical_path).map(|dt| {
                                ParsedMetadata {
                                    timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
                                    gps: None,
                                    description: None,
                                    favorited: false,
                                    people: Vec::new(),
                                    fallback_only: true,
                                }
                            })
                        }
                        MissingDateRule::KeepAsIs | MissingDateRule::Skip => None,
                    },
                };

                out.push(ExportJob {
                    entry,
                    file_name,
                    checkpoint_key: ckpt_key,
                    metadata,
                    album_links,
                    retry_state,
                });
            }

            out
        })
        .collect();

    ExportPlan {
        jobs,
        skipped_count: skipped_count.load(Ordering::Relaxed),
        resumed_count: resumed_count.load(Ordering::Relaxed),
        warnings: warnings.lock().unwrap().clone(),
    }
}
