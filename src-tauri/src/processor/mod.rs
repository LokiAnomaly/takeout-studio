mod cancel;
mod exiftool;
mod metadata;
mod output;
mod paths;
mod progress;
mod queue;

pub use cancel::{CancelToken, ExportCancelState};
pub use output::album_folder_name;
pub use progress::{ProgressSink, TauriProgressSink};

#[cfg(test)]
pub use exiftool::validate_exiftool_args;
#[cfg(test)]
pub use output::create_album_hardlink;
#[cfg(test)]
pub use paths::validate_source_dest_overlap;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use paths::apply_os_file_times;

use crate::archive::{self, ArchiveEntry, EntrySource, ZipCache};
use crate::checkpoint::{self, CheckpointWriter, DoneEntry, OutputDirLock};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use crate::timezone::{self, ResolvedTimestamp};
use exiftool::MetadataWriteOutcome;
use flate2::read::GzDecoder;
use metadata::{ParsedMetadata, parse_sidecar_raw};
use output::{
    AlbumLink, compute_desired_dest, ensure_parent_dir, materialize_album_links, reservation_key,
    reserve_unique_dest,
};
use progress::{PER_FILE_WORK_OVERHEAD, ProgressCtx};
use queue::{ReaderGuard, TgzPostTask, TgzQueue};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use sysinfo::Disks;
use tar::Archive as TarArchive;
use tauri::AppHandle;

const EXIF_HEADER_READ_BYTES: usize = 65_536;
const IO_BUF_CAPACITY: usize = 256 * 1024;

pub fn check_preflight(
    app: Option<&AppHandle>,
    source_paths: &[String],
    output_path: &str,
    decisions: Option<&ReviewDecisions>,
) -> PreflightInfo {
    let target = Path::new(output_path);
    let available_bytes = Disks::new_with_refreshed_list()
        .ok()
        .and_then(|disks| paths::find_best_mount_disk(&disks, target).map(|d| d.available_space()))
        .unwrap_or(0);

    let resource_dir = exiftool::resolve_resource_dir(app);
    let exiftool_available = exiftool::is_exiftool_available(resource_dir.as_deref());

    let overlap_error = paths::validate_source_dest_overlap(source_paths, output_path).err();
    let checkpoint = if overlap_error.is_none() {
        checkpoint::inspect_checkpoint(target, source_paths, decisions)
    } else {
        None
    };

    PreflightInfo {
        available_bytes,
        exiftool_available,
        checkpoint,
        overlap_error,
    }
}

#[derive(Clone)]
struct RetryState {
    existing_dest: PathBuf,
    metadata_done: bool,
    metadata_written: bool,
    album_links_done: bool,
}

struct ExportJob {
    entry: ArchiveEntry,
    file_name: String,
    checkpoint_key: String,
    metadata: Option<ParsedMetadata>,
    album_links: Vec<AlbumLink>,
    retry_state: Option<RetryState>,
}

fn resolve_dest_timestamp(job: &ExportJob, header: &[u8]) -> (bool, Option<ResolvedTimestamp>) {
    let preserve_exif = job
        .metadata
        .as_ref()
        .map(|m| m.should_preserve_existing_exif(&job.entry.logical_path, header))
        .unwrap_or(false);

    if preserve_exif {
        let embedded_ts = dates::read_embedded_exif_from_bytes(header)
            .and_then(|e| e.datetime)
            .map(timezone::resolve_local_filename_timestamp);
        (true, embedded_ts)
    } else {
        (
            false,
            job.metadata.as_ref().and_then(|m| m.timestamp.clone()),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn record_checkpoint_state(
    cw: &CheckpointWriter,
    key: &str,
    out_root: &Path,
    dest: &Path,
    metadata_done: bool,
    metadata_written: bool,
    album_links_done: bool,
    hardlinks: u64,
    ckpt_err_logged: &AtomicBool,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) {
    if let Err(e) = cw.record_state(
        key,
        out_root,
        dest,
        metadata_done,
        metadata_written,
        album_links_done,
        hardlinks,
    ) && !ckpt_err_logged.swap(true, Ordering::SeqCst)
    {
        errors.lock().unwrap().push(ProcessErrorItem {
            file: checkpoint::CHECKPOINT_FILENAME.into(),
            reason: format!("Checkpoint write failed (resume may be incomplete): {}", e),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_job_outputs(
    job: &ExportJob,
    dest: &Path,
    metadata_done: bool,
    wrote_meta: bool,
    already_linked: bool,
    is_retry: bool,
    out_root: &Path,
    decisions: &ReviewDecisions,
    reserved: &Mutex<HashSet<String>>,
    created_dirs: &Mutex<HashSet<PathBuf>>,
    hardlinks_created: &AtomicU64,
    album_copies_fallback: &AtomicU64,
    ckpt: &CheckpointWriter,
    ckpt_err_logged: &AtomicBool,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) {
    let (links_ok, total_created) = if already_linked {
        (true, job.album_links.len() as u64)
    } else {
        let link_outcome = materialize_album_links(
            dest,
            &job.album_links,
            out_root,
            decisions,
            reserved,
            created_dirs,
            hardlinks_created,
            album_copies_fallback,
            is_retry,
        );
        let ok = link_outcome.failed.is_empty();
        if !ok {
            let mut err_guard = errors.lock().unwrap();
            for (failed_dest, reason) in link_outcome.failed {
                err_guard.push(ProcessErrorItem {
                    file: failed_dest.to_string_lossy().into_owned(),
                    reason,
                });
            }
        }
        (ok, link_outcome.total_created)
    };

    // Always record the destination file state (partial or complete) so retries reuse
    // `dest` in place instead of creating `_1` duplicates.
    record_checkpoint_state(
        ckpt,
        &job.checkpoint_key,
        out_root,
        dest,
        metadata_done,
        wrote_meta,
        links_ok,
        total_created,
        ckpt_err_logged,
        errors,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_in_place_metadata(
    job: &ExportJob,
    dest: &Path,
    effective_ts: Option<&ResolvedTimestamp>,
    exif_worker: &mut Option<exiftool::ExifWorker>,
    decisions: &ReviewDecisions,
    cancel: &CancelToken,
    meta_ref: &AtomicU64,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) -> (bool, bool) {
    match (&job.metadata, exif_worker.as_mut()) {
        (Some(meta), Some(worker)) => {
            // Protect embedded dates in videos or >64 KB photo headers from fallback-only overwrites
            if meta.fallback_only && worker.has_embedded_date(dest, cancel) {
                return (true, false);
            }
            match worker.write_metadata_in_place(dest, meta, decisions, cancel) {
                MetadataWriteOutcome::Written => {
                    #[cfg(target_os = "macos")]
                    if let Some(t) = effective_ts {
                        paths::apply_os_file_times(dest, t);
                    }
                    meta_ref.fetch_add(1, Ordering::Relaxed);
                    (true, true)
                }
                MetadataWriteOutcome::AlreadyCorrect => {
                    if let Some(t) = effective_ts {
                        paths::apply_os_file_times(dest, t);
                    }
                    (true, false)
                }
                MetadataWriteOutcome::Failed(reason) => {
                    if let Some(t) = effective_ts {
                        paths::apply_os_file_times(dest, t);
                    }
                    errors.lock().unwrap().push(ProcessErrorItem {
                        file: job.file_name.clone(),
                        reason,
                    });
                    (false, false)
                }
            }
        }
        (Some(meta), None) if meta.has_writable_fields(decisions) => {
            if let Some(t) = effective_ts {
                paths::apply_os_file_times(dest, t);
            }
            errors.lock().unwrap().push(ProcessErrorItem {
                file: job.file_name.clone(),
                reason: "ExifTool is not available; file was copied without writing metadata"
                    .into(),
            });
            (false, false)
        }
        _ => {
            if let Some(t) = effective_ts {
                paths::apply_os_file_times(dest, t);
            }
            (true, false)
        }
    }
}

pub fn run_export_sources(
    app: &AppHandle,
    cancel: &CancelToken,
    source_paths: &[String],
    output_path: &str,
    decisions: &ReviewDecisions,
    resume: bool,
) -> Result<ProcessReport, String> {
    let sink = TauriProgressSink(app);
    let resource_dir = exiftool::resolve_resource_dir(Some(app));
    run_export_with_sink(
        resource_dir,
        &sink,
        cancel,
        source_paths,
        output_path,
        decisions,
        resume,
    )
}

pub fn run_export_with_sink(
    resource_dir: Option<PathBuf>,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
    source_paths: &[String],
    output_path: &str,
    decisions: &ReviewDecisions,
    resume: bool,
) -> Result<ProcessReport, String> {
    decisions.validate()?;
    paths::validate_source_dest_overlap(source_paths, output_path)?;

    let out_root = Path::new(output_path);
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create output folder: {}", e))?;

    // Exclusive cross-process lock on the destination folder
    let _dir_lock = OutputDirLock::acquire(out_root)?;

    // Sweep any stale `.ts-part-*` files left behind by an earlier crash or hard cancel
    checkpoint::sweep_stale_part_files(out_root);

    sink.emit(ProcessProgress {
        current: 0,
        total: 1,
        bytes_processed: 0,
        total_bytes: 0,
        percent: 0.0,
        current_file: if resume {
            "Loading crash-resume checkpoint..."
        } else {
            "Indexing folders & archives..."
        }
        .into(),
        stage: "Preparing export".into(),
        files_per_sec: 0.0,
        mb_per_sec: 0.0,
        eta_seconds: None,
    });

    // Enforce backend checkpoint configuration hash (including source paths) when resuming
    let config_hash = checkpoint::compute_config_hash(decisions, source_paths);
    let seed_entries = if resume {
        match checkpoint::load_valid_checkpoint(out_root) {
            Some(loaded) if !loaded.config_hash.is_empty() && loaded.config_hash == config_hash => {
                loaded.entries
            }
            Some(_) => {
                return Err(
                    "Checkpoint configuration does not match current export settings or sources. Start fresh or restore the previous settings."
                        .into(),
                );
            }
            None => Vec::new(),
        }
    } else {
        checkpoint::remove_checkpoint(out_root);
        Vec::new()
    };

    let mut fully_resumed_keys: HashSet<String> = HashSet::new();
    let mut partial_by_key: HashMap<String, DoneEntry> = HashMap::new();
    let mut initial_reserved: HashSet<String> = HashSet::new();

    for entry in &seed_entries {
        initial_reserved.insert(reservation_key(&out_root.join(&entry.dest_rel)));
        if entry.is_fully_complete() {
            fully_resumed_keys.insert(entry.key.clone());
        } else {
            partial_by_key.insert(entry.key.clone(), entry.clone());
        }
    }

    let use_hardlinks = decisions.album_mode == "hardlink";
    let need_dedup_groups = decisions.duplicate_rule == "keep_first" || use_hardlinks;

    // 1. Collect entries & surface any scan warnings into the final export report
    let collected = archive::collect_sources(source_paths, false, need_dedup_groups)?;
    let preloaded_jsons = collected.preloaded_jsons;
    let warnings = Arc::new(Mutex::new(
        collected
            .scan_warnings
            .into_iter()
            .map(|w| format!("{} — {}", w.entry.unwrap_or(w.source), w.reason))
            .collect::<Vec<String>>(),
    ));

    let mut all_media: Vec<ArchiveEntry> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, Vec<(usize, ArchiveEntry)>> = HashMap::new();

    for entry in collected.entries {
        if archive::is_media_path(&entry.logical_path) {
            all_media.push(entry);
        } else if archive::is_json_path(&entry.logical_path) {
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup
                .entry(entry.logical_path.clone())
                .or_default()
                .push((entry.source_id, entry));
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);
    let skipped_count = Arc::new(AtomicU64::new(0));
    let resumed_count = Arc::new(AtomicU64::new(0));

    // 2. Apply ALL skip rules BEFORE deduplication (fixes C1 so dedup can never pick a doomed copy)
    let mut eligible_media: Vec<ArchiveEntry> = Vec::with_capacity(all_media.len());
    let mut eligible_matches: Vec<DetailedMatch> = Vec::with_capacity(all_media.len());

    for entry in all_media {
        if entry.size == 0 && decisions.skip_corrupted {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if decisions.skip_trash && matcher::is_in_trash_folder(&entry.logical_path) {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if decisions.album_mode == "skip_albums" && album_folder_name(&entry.logical_path).is_some()
        {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        let detailed =
            matcher::match_sidecar_detailed(&entry.logical_path, &json_logical_set, &dir_index);
        if matches!(detailed, DetailedMatch::Missing) && decisions.missing_date_rule == "skip" {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        eligible_media.push(entry);
        eligible_matches.push(detailed);
    }

    // 3. Deduplication + album-preserving survivor selection (fixes C1 & H1)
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
            && (decisions.album_mode == "keep_separate" || decisions.output_mode == "preserve");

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

        let groups = dedup::find_duplicate_groups(&eligible_media);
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
                if decisions.duplicate_rule == "keep_first" {
                    skip_indices.insert(idx);
                }
            }
        }
    }

    // 4. Parallel job preparation & source-aware JSON sidecar parsing
    sink.emit(ProcessProgress {
        current: 0,
        total: eligible_media.len().max(1) as u64,
        bytes_processed: 0,
        total_bytes: 0,
        percent: 0.0,
        current_file: "Parsing JSON sidecars & resolving GPS timezones...".into(),
        stage: "Preparing export".into(),
        files_per_sec: 0.0,
        mb_per_sec: 0.0,
        eta_seconds: None,
    });

    let warnings_prep = Arc::clone(&warnings);
    let jobs: Vec<ExportJob> = eligible_media
        .into_par_iter()
        .zip(eligible_matches.into_par_iter())
        .enumerate()
        .map_init(ZipCache::new, |prep_cache, (idx, (entry, detailed))| {
            if cancel.is_cancelled() {
                return None;
            }

            if skip_indices.contains(&idx) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            let ckpt_key =
                checkpoint::entry_key(&entry.unique_source_tag(), &entry.logical_path, entry.size);
            if fully_resumed_keys.contains(&ckpt_key) {
                resumed_count.fetch_add(1, Ordering::Relaxed);
                return None;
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
                && decisions.output_mode != "preserve"
                && let Some(self_album) = album_folder_name(&entry.logical_path)
                && !album_links.iter().any(|l| l.album_name == self_album)
            {
                album_links.push(AlbumLink {
                    album_name: self_album,
                    logical_path: entry.logical_path.clone(),
                });
            }

            let read_json =
                |jl: &PathBuf, source_id: usize, cache: &mut ZipCache| -> Option<String> {
                    if let Some(raw) = preloaded_jsons.get(&(source_id, jl.clone())) {
                        return Some(raw.clone());
                    }
                    if let Some((_, raw)) = preloaded_jsons.iter().find(|((_, p), _)| p == jl) {
                        return Some(raw.clone());
                    }
                    let cands = json_lookup.get(jl)?;
                    let chosen = cands
                        .iter()
                        .find(|(sid, _)| *sid == source_id)
                        .or_else(|| cands.first())?;
                    match chosen.1.read_to_string(cache) {
                        Ok(s) => Some(s),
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
                    match read_json(&json_logical, entry.source_id, prep_cache) {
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
                    if decisions.ambiguous_rule == "use_first_match" {
                        candidates
                            .first()
                            .and_then(|jl| read_json(jl, entry.source_id, prep_cache))
                            .and_then(|raw| parse_sidecar_raw(&raw, &entry.logical_path, decisions))
                    } else {
                        None
                    }
                }
                DetailedMatch::Missing => {
                    match decisions.missing_date_rule.as_str() {
                        "parse_filename" => dates::parse_date_from_filename(&entry.logical_path)
                            .map(|dt| ParsedMetadata {
                                timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
                                gps: None,
                                description: None,
                                favorited: false,
                                people: Vec::new(),
                                fallback_only: true,
                            }),
                        "use_folder_year" => dates::parse_year_from_folder(&entry.logical_path)
                            .map(|dt| ParsedMetadata {
                                timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
                                gps: None,
                                description: None,
                                favorited: false,
                                people: Vec::new(),
                                fallback_only: true,
                            }),
                        _ => None,
                    }
                }
            };

            Some(ExportJob {
                entry,
                file_name,
                checkpoint_key: ckpt_key,
                metadata,
                album_links,
                retry_state,
            })
        })
        .flatten()
        .collect();

    if cancel.is_cancelled() {
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: skipped_count.load(Ordering::Relaxed),
            hardlinks_created: 0,
            album_copies_fallback: 0,
            resumed_count: resumed_count.load(Ordering::Relaxed),
            cancelled: true,
            errors: Vec::new(),
            warnings: warnings.lock().unwrap().clone(),
        });
    }

    let total = jobs.len() as u64;
    if total == 0 {
        checkpoint::remove_checkpoint(out_root);
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: skipped_count.load(Ordering::Relaxed),
            hardlinks_created: 0,
            album_copies_fallback: 0,
            resumed_count: resumed_count.load(Ordering::Relaxed),
            cancelled: false,
            errors: Vec::new(),
            warnings: warnings.lock().unwrap().clone(),
        });
    }

    let checkpoint_writer = Arc::new(
        CheckpointWriter::open_with_seed(out_root, &config_hash, &seed_entries)
            .map_err(|e| format!("Cannot initialize export checkpoint: {}", e))?,
    );
    let ckpt_err_logged = Arc::new(AtomicBool::new(false));

    let total_bytes: u64 = jobs.iter().map(|j| j.entry.size).sum();
    let total_work: u64 = jobs
        .iter()
        .map(|j| j.entry.size.saturating_add(PER_FILE_WORK_OVERHEAD))
        .sum();

    let mut disk_zip_indices: Vec<usize> = Vec::new();
    let mut tgz_plans: HashMap<PathBuf, HashMap<usize, usize>> = HashMap::new();

    for (job_idx, job) in jobs.iter().enumerate() {
        // In-place retries already have their extracted file on disk — skip TGZ re-extraction
        if job.retry_state.is_some() {
            disk_zip_indices.push(job_idx);
            continue;
        }
        match &job.entry.source {
            EntrySource::Tgz {
                tgz_path,
                entry_index,
                ..
            } => {
                tgz_plans
                    .entry(tgz_path.clone())
                    .or_default()
                    .insert(*entry_index, job_idx);
            }
            _ => disk_zip_indices.push(job_idx),
        }
    }

    let on_hdd = paths::is_hdd_involved(source_paths, out_root);
    if on_hdd {
        disk_zip_indices.sort_unstable_by(|&a, &b| {
            match (&jobs[a].entry.source, &jobs[b].entry.source) {
                (
                    EntrySource::Zip {
                        zip_path: za,
                        entry_index: ia,
                        ..
                    },
                    EntrySource::Zip {
                        zip_path: zb,
                        entry_index: ib,
                        ..
                    },
                ) => za.cmp(zb).then_with(|| ia.cmp(ib)),
                _ => jobs[a].entry.logical_path.cmp(&jobs[b].entry.logical_path),
            }
        });
    } else {
        disk_zip_indices.sort_unstable_by(|&a, &b| jobs[b].entry.size.cmp(&jobs[a].entry.size));
    }

    let worker_count = if on_hdd {
        2.min(jobs.len()).max(1)
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4)
            .min(jobs.len())
            .max(1)
    };

    sink.emit(ProcessProgress {
        current: 0,
        total,
        bytes_processed: 0,
        total_bytes,
        percent: 0.0,
        current_file: jobs[0].file_name.clone(),
        stage: "Extracting & writing metadata".into(),
        files_per_sec: 0.0,
        mb_per_sec: 0.0,
        eta_seconds: None,
    });

    let jobs_arc = Arc::new(jobs);
    let dz_arc = Arc::new(disk_zip_indices);
    let next_dz_idx = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let bytes_processed = Arc::new(AtomicU64::new(0));
    let work_completed = Arc::new(AtomicU64::new(0));
    let last_emit_ms = Arc::new(AtomicU64::new(0));
    let exported_count = Arc::new(AtomicU64::new(0));
    let metadata_written = Arc::new(AtomicU64::new(0));
    let hardlinks_created = Arc::new(AtomicU64::new(0));
    let album_copies_fallback = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(Mutex::new(Vec::<ProcessErrorItem>::new()));
    let reserved_dests = Arc::new(Mutex::new(initial_reserved));
    let created_dirs = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let tgz_queue = Arc::new(TgzQueue::new(
        tgz_plans.len(),
        worker_count * 2,
        cancel.clone(),
    ));
    let started_at = Instant::now();

    let out_root_buf = out_root.to_path_buf();
    let decisions_clone = decisions.clone();
    let resource_dir_ref = &resource_dir;

    std::thread::scope(|s| {
        // Sequential single-pass reader threads for `.tgz`/`.tar.gz` archives
        for (tgz_path, plan) in tgz_plans {
            let jobs_ref = Arc::clone(&jobs_arc);
            let queue_ref = Arc::clone(&tgz_queue);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let hardlinks_ref = Arc::clone(&hardlinks_created);
            let copies_ref = Arc::clone(&album_copies_fallback);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let created_dirs_ref = Arc::clone(&created_dirs);
            let completed_ref = Arc::clone(&completed);
            let bytes_ref = Arc::clone(&bytes_processed);
            let work_ref = Arc::clone(&work_completed);
            let last_emit_ref = Arc::clone(&last_emit_ms);
            let ckpt_ref = Arc::clone(&checkpoint_writer);
            let ckpt_err_ref = Arc::clone(&ckpt_err_logged);
            let cancel_ref = cancel.clone();
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let _guard = ReaderGuard(&queue_ref);
                let progress = ProgressCtx {
                    sink,
                    total,
                    total_bytes,
                    total_work,
                    worker_count,
                    started_at,
                    completed: &completed_ref,
                    bytes_processed: &bytes_ref,
                    work_completed: &work_ref,
                    last_emit_ms: &last_emit_ref,
                };

                let file = match File::open(&tgz_path) {
                    Ok(f) => f,
                    Err(e) => {
                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                            file: tgz_path.to_string_lossy().into_owned(),
                            reason: format!("Cannot open TGZ: {}", e),
                        });
                        return;
                    }
                };
                let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
                let gz = GzDecoder::new(reader);
                let mut archive = TarArchive::new(gz);
                let entries = match archive.entries() {
                    Ok(e) => e,
                    Err(e) => {
                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                            file: tgz_path.to_string_lossy().into_owned(),
                            reason: format!("Cannot read TGZ entries: {}", e),
                        });
                        return;
                    }
                };

                let mut remaining = plan.len();
                for (entry_index, entry_res) in entries.enumerate() {
                    if cancel_ref.is_cancelled() || remaining == 0 {
                        break;
                    }
                    let mut tar_entry = match entry_res {
                        Ok(e) => e,
                        Err(err) => {
                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                file: tgz_path.to_string_lossy().into_owned(),
                                reason: format!("Corrupted TGZ entry #{}: {}", entry_index, err),
                            });
                            break;
                        }
                    };
                    let Some(&job_idx) = plan.get(&entry_index) else {
                        continue;
                    };
                    remaining -= 1;

                    let job = &jobs_ref[job_idx];
                    let entry_size = tar_entry.size();

                    let stream_res = archive::stream_tar_entry_with_header(
                        &mut tar_entry,
                        entry_size,
                        EXIF_HEADER_READ_BYTES,
                        |header| {
                            let (_, effective_ts) = resolve_dest_timestamp(job, header);
                            let ext_override = if dec_ref.fix_wrong_extensions {
                                archive::detect_wrong_extension(&job.entry.logical_path, header)
                            } else {
                                None
                            };
                            let desired = compute_desired_dest(
                                &job.entry.logical_path,
                                out_ref,
                                effective_ts.as_ref(),
                                dec_ref,
                                ext_override,
                            );
                            let dest = reserve_unique_dest(desired, &reserved_ref);
                            ensure_parent_dir(&dest, &created_dirs_ref)?;
                            Ok(dest)
                        },
                    );

                    match stream_res {
                        Ok((dest, header)) => {
                            exported_ref.fetch_add(1, Ordering::Relaxed);

                            let (preserve_exif, effective_ts) =
                                resolve_dest_timestamp(job, &header);
                            let needs_exif = !preserve_exif
                                && job
                                    .metadata
                                    .as_ref()
                                    .map(|m| m.has_writable_fields(dec_ref))
                                    .unwrap_or(false);
                            let smart_skip = !preserve_exif
                                && job
                                    .metadata
                                    .as_ref()
                                    .map(|m| m.can_skip_exiftool(&dest, &header, dec_ref))
                                    .unwrap_or(false);

                            if needs_exif && !smart_skip {
                                // Record partial checkpoint before queueing so a cancel never
                                // leaves an unrecorded file on disk
                                record_checkpoint_state(
                                    &ckpt_ref,
                                    &job.checkpoint_key,
                                    out_ref,
                                    &dest,
                                    false,
                                    false,
                                    job.album_links.is_empty(),
                                    0,
                                    &ckpt_err_ref,
                                    &errors_ref,
                                );
                                if !queue_ref.push(TgzPostTask {
                                    job_idx,
                                    dest,
                                    header,
                                }) {
                                    break;
                                }
                            } else {
                                if smart_skip {
                                    if let Some(ref t) = effective_ts {
                                        paths::apply_os_file_times(&dest, t);
                                    }
                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                }
                                finalize_job_outputs(
                                    job,
                                    &dest,
                                    true,
                                    smart_skip,
                                    false,
                                    false,
                                    out_ref,
                                    dec_ref,
                                    &reserved_ref,
                                    &created_dirs_ref,
                                    &hardlinks_ref,
                                    &copies_ref,
                                    &ckpt_ref,
                                    &ckpt_err_ref,
                                    &errors_ref,
                                );
                                progress.record(job.entry.size, &job.file_name);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                            if dec_ref.skip_corrupted {
                                skipped_ref.fetch_add(1, Ordering::Relaxed);
                            } else {
                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                    file: job.file_name.clone(),
                                    reason: "Unreadable or corrupted TGZ entry".into(),
                                });
                            }
                            progress.record(job.entry.size, &job.file_name);
                        }
                        Err(e) => {
                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                file: job.file_name.clone(),
                                reason: format!("Export failed: {}", e),
                            });
                            progress.record(job.entry.size, &job.file_name);
                        }
                    }
                }

                // Surface truncated TGZ archives that ended before all planned entries were seen
                if remaining > 0 && !cancel_ref.is_cancelled() {
                    errors_ref.lock().unwrap().push(ProcessErrorItem {
                        file: tgz_path.to_string_lossy().into_owned(),
                        reason: format!(
                            "TGZ archive ended early ({} planned {} could not be extracted)",
                            remaining,
                            if remaining == 1 { "file" } else { "files" }
                        ),
                    });
                }
            });
        }

        // ExifWorker pool for Disk/ZIP jobs, in-place retries, and extracted TGZ metadata writes
        for _ in 0..worker_count {
            let jobs_ref = Arc::clone(&jobs_arc);
            let dz_ref = Arc::clone(&dz_arc);
            let next_dz_ref = Arc::clone(&next_dz_idx);
            let queue_ref = Arc::clone(&tgz_queue);
            let completed_ref = Arc::clone(&completed);
            let bytes_ref = Arc::clone(&bytes_processed);
            let work_ref = Arc::clone(&work_completed);
            let last_emit_ref = Arc::clone(&last_emit_ms);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let hardlinks_ref = Arc::clone(&hardlinks_created);
            let copies_ref = Arc::clone(&album_copies_fallback);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let created_dirs_ref = Arc::clone(&created_dirs);
            let ckpt_ref = Arc::clone(&checkpoint_writer);
            let ckpt_err_ref = Arc::clone(&ckpt_err_logged);
            let cancel_ref = cancel.clone();
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let mut exif_worker = exiftool::ExifWorker::spawn(resource_dir_ref.clone());
                let mut zip_cache = ZipCache::new();
                let progress = ProgressCtx {
                    sink,
                    total,
                    total_bytes,
                    total_work,
                    worker_count,
                    started_at,
                    completed: &completed_ref,
                    bytes_processed: &bytes_ref,
                    work_completed: &work_ref,
                    last_emit_ms: &last_emit_ref,
                };

                loop {
                    if cancel_ref.is_cancelled() {
                        break;
                    }

                    if let Some(task) = queue_ref.try_pop() {
                        let job = &jobs_ref[task.job_idx];
                        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                        let (metadata_ok, wrote_meta) = apply_in_place_metadata(
                            job,
                            &task.dest,
                            ts,
                            &mut exif_worker,
                            dec_ref,
                            &cancel_ref,
                            &meta_ref,
                            &errors_ref,
                        );
                        let _ = task.header;
                        finalize_job_outputs(
                            job,
                            &task.dest,
                            metadata_ok,
                            wrote_meta,
                            false,
                            false,
                            out_ref,
                            dec_ref,
                            &reserved_ref,
                            &created_dirs_ref,
                            &hardlinks_ref,
                            &copies_ref,
                            &ckpt_ref,
                            &ckpt_err_ref,
                            &errors_ref,
                        );
                        progress.record(job.entry.size, &job.file_name);
                        continue;
                    }

                    let dz_pos = next_dz_ref.fetch_add(1, Ordering::Relaxed);
                    if dz_pos < dz_ref.len() {
                        let job = &jobs_ref[dz_ref[dz_pos]];

                        // In-place retry for partially completed jobs (fixes H3: zero `_1` duplicates)
                        if let Some(ref retry) = job.retry_state {
                            let dest = &retry.existing_dest;
                            let mut metadata_ok = retry.metadata_done;
                            let mut wrote_meta = retry.metadata_written;

                            if !retry.metadata_done {
                                let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                                let needs_exif = job
                                    .metadata
                                    .as_ref()
                                    .map(|m| m.has_writable_fields(dec_ref))
                                    .unwrap_or(false);
                                if needs_exif {
                                    let (ok, wrote) = apply_in_place_metadata(
                                        job,
                                        dest,
                                        ts,
                                        &mut exif_worker,
                                        dec_ref,
                                        &cancel_ref,
                                        &meta_ref,
                                        &errors_ref,
                                    );
                                    metadata_ok = ok;
                                    wrote_meta = wrote;
                                } else {
                                    metadata_ok = true;
                                }
                            }

                            finalize_job_outputs(
                                job,
                                dest,
                                metadata_ok,
                                wrote_meta,
                                retry.album_links_done,
                                true,
                                out_ref,
                                dec_ref,
                                &reserved_ref,
                                &created_dirs_ref,
                                &hardlinks_ref,
                                &copies_ref,
                                &ckpt_ref,
                                &ckpt_err_ref,
                                &errors_ref,
                            );
                            progress.record(job.entry.size, &job.file_name);
                            continue;
                        }

                        match &job.entry.source {
                            EntrySource::Disk(src_path) => {
                                match job.entry.read_prefix(EXIF_HEADER_READ_BYTES, &mut zip_cache)
                                {
                                    Ok(header) if !header.is_empty() => {
                                        let (mut preserve_exif, effective_ts) =
                                            resolve_dest_timestamp(job, &header);
                                        // Protect videos and >64 KB photo EXIF from fallback-only overwrites
                                        if !preserve_exif
                                            && job
                                                .metadata
                                                .as_ref()
                                                .is_some_and(|m| m.fallback_only)
                                            && let Some(worker) = exif_worker.as_mut()
                                            && worker.has_embedded_date(src_path, &cancel_ref)
                                        {
                                            preserve_exif = true;
                                        }

                                        let ext_override = if dec_ref.fix_wrong_extensions {
                                            archive::detect_wrong_extension(
                                                &job.entry.logical_path,
                                                &header,
                                            )
                                        } else {
                                            None
                                        };
                                        let desired = compute_desired_dest(
                                            &job.entry.logical_path,
                                            out_ref,
                                            effective_ts.as_ref(),
                                            dec_ref,
                                            ext_override,
                                        );
                                        let dest = reserve_unique_dest(desired, &reserved_ref);

                                        if let Err(e) = ensure_parent_dir(&dest, &created_dirs_ref)
                                        {
                                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                file: job.file_name.clone(),
                                                reason: format!("Could not create folder: {}", e),
                                            });
                                        } else {
                                            let needs_exif = !preserve_exif
                                                && job
                                                    .metadata
                                                    .as_ref()
                                                    .map(|m| m.has_writable_fields(dec_ref))
                                                    .unwrap_or(false);
                                            let smart_skip = !preserve_exif
                                                && job
                                                    .metadata
                                                    .as_ref()
                                                    .map(|m| {
                                                        m.can_skip_exiftool(
                                                            &dest, &header, dec_ref,
                                                        )
                                                    })
                                                    .unwrap_or(false);

                                            let mut copied_via_exiftool = false;
                                            let mut metadata_ok = true;
                                            let mut wrote_meta = false;

                                            if needs_exif
                                                && !smart_skip
                                                && ext_override.is_none()
                                                && let (Some(meta), Some(worker)) =
                                                    (&job.metadata, exif_worker.as_mut())
                                            {
                                                match worker.write_metadata_to_output(
                                                    src_path,
                                                    &dest,
                                                    meta,
                                                    dec_ref,
                                                    &cancel_ref,
                                                ) {
                                                    MetadataWriteOutcome::Written => {
                                                        #[cfg(target_os = "macos")]
                                                        if let Some(ref t) = effective_ts {
                                                            paths::apply_os_file_times(&dest, t);
                                                        }
                                                        copied_via_exiftool = true;
                                                        wrote_meta = true;
                                                        exported_ref
                                                            .fetch_add(1, Ordering::Relaxed);
                                                        meta_ref.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    MetadataWriteOutcome::AlreadyCorrect => {
                                                        if let Some(ref t) = effective_ts {
                                                            paths::apply_os_file_times(&dest, t);
                                                        }
                                                        copied_via_exiftool = true;
                                                        exported_ref
                                                            .fetch_add(1, Ordering::Relaxed);
                                                    }
                                                    MetadataWriteOutcome::Failed(reason) => {
                                                        metadata_ok = false;
                                                        errors_ref.lock().unwrap().push(
                                                            ProcessErrorItem {
                                                                file: job.file_name.clone(),
                                                                reason,
                                                            },
                                                        );
                                                    }
                                                }
                                            }

                                            if copied_via_exiftool {
                                                finalize_job_outputs(
                                                    job,
                                                    &dest,
                                                    metadata_ok,
                                                    wrote_meta,
                                                    false,
                                                    false,
                                                    out_ref,
                                                    dec_ref,
                                                    &reserved_ref,
                                                    &created_dirs_ref,
                                                    &hardlinks_ref,
                                                    &copies_ref,
                                                    &ckpt_ref,
                                                    &ckpt_err_ref,
                                                    &errors_ref,
                                                );
                                            } else if let Err(e) =
                                                archive::atomic_copy_file(src_path, &dest)
                                            {
                                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                    file: job.file_name.clone(),
                                                    reason: format!("Export failed: {}", e),
                                                });
                                            } else {
                                                exported_ref.fetch_add(1, Ordering::Relaxed);

                                                if smart_skip {
                                                    if let Some(ref t) = effective_ts {
                                                        paths::apply_os_file_times(&dest, t);
                                                    }
                                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                                    wrote_meta = true;
                                                } else if needs_exif && ext_override.is_some() {
                                                    let (ok, wrote) = apply_in_place_metadata(
                                                        job,
                                                        &dest,
                                                        effective_ts.as_ref(),
                                                        &mut exif_worker,
                                                        dec_ref,
                                                        &cancel_ref,
                                                        &meta_ref,
                                                        &errors_ref,
                                                    );
                                                    metadata_ok = ok;
                                                    wrote_meta = wrote;
                                                } else if needs_exif
                                                    && exif_worker.is_none()
                                                    && metadata_ok
                                                {
                                                    if let Some(ref t) = effective_ts {
                                                        paths::apply_os_file_times(&dest, t);
                                                    }
                                                    metadata_ok = false;
                                                    errors_ref.lock().unwrap().push(
                                                        ProcessErrorItem {
                                                            file: job.file_name.clone(),
                                                            reason: "ExifTool is not available; file was copied without writing metadata".into(),
                                                        },
                                                    );
                                                } else if !preserve_exif
                                                    && let Some(ref t) = effective_ts
                                                {
                                                    paths::apply_os_file_times(&dest, t);
                                                }

                                                finalize_job_outputs(
                                                    job,
                                                    &dest,
                                                    metadata_ok,
                                                    wrote_meta,
                                                    false,
                                                    false,
                                                    out_ref,
                                                    dec_ref,
                                                    &reserved_ref,
                                                    &created_dirs_ref,
                                                    &hardlinks_ref,
                                                    &copies_ref,
                                                    &ckpt_ref,
                                                    &ckpt_err_ref,
                                                    &errors_ref,
                                                );
                                            }
                                        }
                                    }
                                    _ => {
                                        if dec_ref.skip_corrupted {
                                            skipped_ref.fetch_add(1, Ordering::Relaxed);
                                        } else {
                                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                file: job.file_name.clone(),
                                                reason: "Unreadable or corrupted file".into(),
                                            });
                                        }
                                    }
                                }
                            }
                            EntrySource::Zip { .. } => {
                                let stream_res = job.entry.stream_zip_with_header(
                                    EXIF_HEADER_READ_BYTES,
                                    &mut zip_cache,
                                    |header| {
                                        let (_, effective_ts) =
                                            resolve_dest_timestamp(job, header);
                                        let ext_override = if dec_ref.fix_wrong_extensions {
                                            archive::detect_wrong_extension(
                                                &job.entry.logical_path,
                                                header,
                                            )
                                        } else {
                                            None
                                        };
                                        let desired = compute_desired_dest(
                                            &job.entry.logical_path,
                                            out_ref,
                                            effective_ts.as_ref(),
                                            dec_ref,
                                            ext_override,
                                        );
                                        let dest = reserve_unique_dest(desired, &reserved_ref);
                                        ensure_parent_dir(&dest, &created_dirs_ref)?;
                                        Ok(dest)
                                    },
                                );

                                match stream_res {
                                    Ok((dest, header)) => {
                                        exported_ref.fetch_add(1, Ordering::Relaxed);
                                        let mut metadata_ok = true;
                                        let mut wrote_meta = false;

                                        let (preserve_exif, effective_ts) =
                                            resolve_dest_timestamp(job, &header);
                                        let needs_exif = !preserve_exif
                                            && job
                                                .metadata
                                                .as_ref()
                                                .map(|m| m.has_writable_fields(dec_ref))
                                                .unwrap_or(false);
                                        let smart_skip = !preserve_exif
                                            && job
                                                .metadata
                                                .as_ref()
                                                .map(|m| {
                                                    m.can_skip_exiftool(&dest, &header, dec_ref)
                                                })
                                                .unwrap_or(false);

                                        if smart_skip {
                                            if let Some(ref t) = effective_ts {
                                                paths::apply_os_file_times(&dest, t);
                                            }
                                            meta_ref.fetch_add(1, Ordering::Relaxed);
                                            wrote_meta = true;
                                        } else if needs_exif {
                                            let (ok, wrote) = apply_in_place_metadata(
                                                job,
                                                &dest,
                                                effective_ts.as_ref(),
                                                &mut exif_worker,
                                                dec_ref,
                                                &cancel_ref,
                                                &meta_ref,
                                                &errors_ref,
                                            );
                                            metadata_ok = ok;
                                            wrote_meta = wrote;
                                        }

                                        finalize_job_outputs(
                                            job,
                                            &dest,
                                            metadata_ok,
                                            wrote_meta,
                                            false,
                                            false,
                                            out_ref,
                                            dec_ref,
                                            &reserved_ref,
                                            &created_dirs_ref,
                                            &hardlinks_ref,
                                            &copies_ref,
                                            &ckpt_ref,
                                            &ckpt_err_ref,
                                            &errors_ref,
                                        );
                                    }
                                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                                        if dec_ref.skip_corrupted {
                                            skipped_ref.fetch_add(1, Ordering::Relaxed);
                                        } else {
                                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                file: job.file_name.clone(),
                                                reason: "Unreadable or corrupted ZIP entry".into(),
                                            });
                                        }
                                    }
                                    Err(e) => {
                                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                                            file: job.file_name.clone(),
                                            reason: format!("Export failed: {}", e),
                                        });
                                    }
                                }
                            }
                            EntrySource::Tgz { .. } => {}
                        }

                        progress.record(job.entry.size, &job.file_name);
                        continue;
                    }

                    if let Some(task) = queue_ref.wait_pop_or_done() {
                        let job = &jobs_ref[task.job_idx];
                        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                        let (metadata_ok, wrote_meta) = apply_in_place_metadata(
                            job,
                            &task.dest,
                            ts,
                            &mut exif_worker,
                            dec_ref,
                            &cancel_ref,
                            &meta_ref,
                            &errors_ref,
                        );
                        let _ = task.header;
                        finalize_job_outputs(
                            job,
                            &task.dest,
                            metadata_ok,
                            wrote_meta,
                            false,
                            false,
                            out_ref,
                            dec_ref,
                            &reserved_ref,
                            &created_dirs_ref,
                            &hardlinks_ref,
                            &copies_ref,
                            &ckpt_ref,
                            &ckpt_err_ref,
                            &errors_ref,
                        );
                        progress.record(job.entry.size, &job.file_name);
                    } else {
                        break;
                    }
                }

                if let Some(worker) = exif_worker {
                    worker.shutdown();
                }
            });
        }
    });

    if let Err(e) = checkpoint_writer.flush_and_sync()
        && !ckpt_err_logged.swap(true, Ordering::SeqCst)
    {
        errors.lock().unwrap().push(ProcessErrorItem {
            file: checkpoint::CHECKPOINT_FILENAME.into(),
            reason: format!("Checkpoint sync failed (resume may be incomplete): {}", e),
        });
    }
    drop(checkpoint_writer);

    let was_cancelled = cancel.is_cancelled();
    let final_errors = match Arc::try_unwrap(errors) {
        Ok(m) => m.into_inner().unwrap_or_default(),
        Err(arc) => arc.lock().unwrap().clone(),
    };
    let final_warnings = match Arc::try_unwrap(warnings) {
        Ok(m) => m.into_inner().unwrap_or_default(),
        Err(arc) => arc.lock().unwrap().clone(),
    };

    if !was_cancelled && final_errors.is_empty() {
        checkpoint::remove_checkpoint(out_root);
    }

    Ok(ProcessReport {
        output_path: output_path.to_string(),
        exported_count: exported_count.load(Ordering::Relaxed),
        metadata_written: metadata_written.load(Ordering::Relaxed),
        skipped_count: skipped_count.load(Ordering::Relaxed),
        hardlinks_created: hardlinks_created.load(Ordering::Relaxed),
        album_copies_fallback: album_copies_fallback.load(Ordering::Relaxed),
        resumed_count: resumed_count.load(Ordering::Relaxed),
        cancelled: was_cancelled,
        errors: final_errors,
        warnings: final_warnings,
    })
}
