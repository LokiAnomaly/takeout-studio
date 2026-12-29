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

#[cfg(target_os = "macos")]
pub(crate) use paths::apply_os_file_times;

use crate::archive::{self, ArchiveEntry, EntrySource, ZipCache};
use crate::checkpoint::{self, CheckpointWriter, OutputDirLock};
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
    AlbumLink, compute_desired_dest, ensure_parent_dir, materialize_album_links,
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
        checkpoint::inspect_checkpoint(target, decisions)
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

struct ExportJob {
    entry: ArchiveEntry,
    file_name: String,
    checkpoint_key: String,
    metadata: Option<ParsedMetadata>,
    album_links: Vec<AlbumLink>,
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
fn record_checkpoint_entry(
    cw: &CheckpointWriter,
    key: &str,
    out_root: &Path,
    dest: &Path,
    metadata_written: bool,
    hardlinks: u64,
    ckpt_err_logged: &AtomicBool,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) {
    if let Err(e) = cw.record(key, out_root, dest, metadata_written, hardlinks)
        && !ckpt_err_logged.swap(true, Ordering::SeqCst)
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
    metadata_ok: bool,
    wrote_meta: bool,
    out_root: &Path,
    decisions: &ReviewDecisions,
    reserved: &Mutex<HashSet<PathBuf>>,
    created_dirs: &Mutex<HashSet<PathBuf>>,
    hardlinks_created: &AtomicU64,
    album_copies_fallback: &AtomicU64,
    ckpt: &CheckpointWriter,
    ckpt_err_logged: &AtomicBool,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) {
    let link_outcome = materialize_album_links(
        dest,
        &job.album_links,
        out_root,
        decisions,
        reserved,
        created_dirs,
        hardlinks_created,
        album_copies_fallback,
    );

    let links_ok = link_outcome.failed.is_empty();
    if !links_ok {
        let mut err_guard = errors.lock().unwrap();
        for (failed_dest, reason) in link_outcome.failed {
            err_guard.push(ProcessErrorItem {
                file: failed_dest.to_string_lossy().into_owned(),
                reason,
            });
        }
    }

    if metadata_ok && links_ok {
        record_checkpoint_entry(
            ckpt,
            &job.checkpoint_key,
            out_root,
            dest,
            wrote_meta,
            link_outcome.total_created,
            ckpt_err_logged,
            errors,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_in_place_metadata(
    job: &ExportJob,
    dest: &Path,
    effective_ts: Option<&ResolvedTimestamp>,
    exif_worker: &mut Option<exiftool::ExifWorker>,
    decisions: &ReviewDecisions,
    meta_ref: &AtomicU64,
    errors: &Mutex<Vec<ProcessErrorItem>>,
) -> (bool, bool) {
    match (&job.metadata, exif_worker.as_mut()) {
        (Some(meta), Some(worker)) => match worker.write_metadata_in_place(dest, meta, decisions) {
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
        },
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

    // Enforce backend checkpoint configuration hash when resuming; otherwise clear stale checkpoint
    let config_hash = checkpoint::compute_config_hash(decisions);
    let seed_entries = if resume {
        match checkpoint::load_valid_checkpoint(out_root) {
            Some(loaded) if !loaded.config_hash.is_empty() && loaded.config_hash == config_hash => {
                loaded.entries
            }
            Some(_) => {
                return Err(
                    "Checkpoint configuration does not match current export settings. Start fresh or restore the previous settings."
                        .into(),
                );
            }
            None => Vec::new(),
        }
    } else {
        checkpoint::remove_checkpoint(out_root);
        Vec::new()
    };

    let resumed_keys: HashSet<String> = seed_entries.iter().map(|e| e.key.clone()).collect();
    let initial_reserved: HashSet<PathBuf> = seed_entries
        .iter()
        .map(|e| out_root.join(&e.dest_rel))
        .collect();

    let use_hardlinks = decisions.album_mode == "hardlink";
    let need_dedup_groups = decisions.duplicate_rule == "keep_first" || use_hardlinks;

    // 1. Collect entries (and single-pass hash/JSON preload for `.tgz` archives)
    let collected = archive::collect_sources(source_paths, false, need_dedup_groups)?;
    let preloaded_jsons = collected.preloaded_jsons;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, ArchiveEntry> = HashMap::new();

    for entry in collected.entries {
        if archive::is_media_path(&entry.logical_path) {
            media_entries.push(entry);
        } else if archive::is_json_path(&entry.logical_path) {
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup.insert(entry.logical_path.clone(), entry);
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);
    let skipped_count = Arc::new(AtomicU64::new(0));
    let resumed_count = Arc::new(AtomicU64::new(0));

    // 2. Deduplication + canonical timeline selection for hardlink albums
    let mut skip_indices: HashSet<usize> = HashSet::new();
    let mut links_by_primary: HashMap<usize, Vec<AlbumLink>> = HashMap::new();

    if need_dedup_groups {
        sink.emit(ProcessProgress {
            current: 0,
            total: media_entries.len().max(1) as u64,
            bytes_processed: 0,
            total_bytes: 0,
            percent: 0.0,
            current_file: "Checking byte-exact duplicates (BLAKE3)...".into(),
            stage: "Deduplicating".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        });

        let groups = dedup::find_duplicate_groups(&media_entries);
        for group in groups {
            let eligible: Vec<usize> = group
                .into_iter()
                .filter(|&i| {
                    let e = &media_entries[i];
                    !(e.size == 0 && decisions.skip_corrupted)
                        && !(decisions.skip_trash && matcher::is_in_trash_folder(&e.logical_path))
                })
                .collect();

            if eligible.is_empty() {
                continue;
            }

            let primary_idx = if use_hardlinks {
                eligible
                    .iter()
                    .copied()
                    .find(|&i| album_folder_name(&media_entries[i].logical_path).is_none())
                    .unwrap_or(eligible[0])
            } else {
                eligible[0]
            };

            let mut seen_albums: HashSet<String> = HashSet::new();
            if use_hardlinks
                && let Some(a) = album_folder_name(&media_entries[primary_idx].logical_path)
            {
                seen_albums.insert(a);
            }

            for idx in eligible {
                if idx == primary_idx {
                    continue;
                }
                if use_hardlinks
                    && let Some(album_name) = album_folder_name(&media_entries[idx].logical_path)
                {
                    if seen_albums.insert(album_name.clone()) {
                        links_by_primary
                            .entry(primary_idx)
                            .or_default()
                            .push(AlbumLink {
                                album_name,
                                logical_path: media_entries[idx].logical_path.clone(),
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

    // 3. Parallel job preparation & JSON sidecar parsing (skipping resumed entries)
    sink.emit(ProcessProgress {
        current: 0,
        total: media_entries.len().max(1) as u64,
        bytes_processed: 0,
        total_bytes: 0,
        percent: 0.0,
        current_file: "Parsing JSON sidecars & resolving GPS timezones...".into(),
        stage: "Preparing export".into(),
        files_per_sec: 0.0,
        mb_per_sec: 0.0,
        eta_seconds: None,
    });

    let jobs: Vec<ExportJob> = media_entries
        .into_par_iter()
        .enumerate()
        .map_init(ZipCache::new, |prep_cache, (idx, entry)| {
            if cancel.is_cancelled() {
                return None;
            }

            if entry.size == 0 && decisions.skip_corrupted {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if decisions.skip_trash && matcher::is_in_trash_folder(&entry.logical_path) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if decisions.album_mode == "skip_albums"
                && album_folder_name(&entry.logical_path).is_some()
            {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if skip_indices.contains(&idx) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            let ckpt_key = checkpoint::entry_key(&entry.logical_path, entry.size);
            if resumed_keys.contains(&ckpt_key) {
                resumed_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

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

            let read_json = |jl: &PathBuf, cache: &mut ZipCache| -> Option<String> {
                preloaded_jsons.get(jl).cloned().or_else(|| {
                    json_lookup
                        .get(jl)
                        .and_then(|je| je.read_to_string(cache).ok())
                })
            };

            let detailed =
                matcher::match_sidecar_detailed(&entry.logical_path, &json_logical_set, &dir_index);
            let metadata: Option<ParsedMetadata> = match detailed {
                DetailedMatch::Matched(json_logical) => read_json(&json_logical, prep_cache)
                    .and_then(|raw| parse_sidecar_raw(&raw, &entry.logical_path, decisions)),
                DetailedMatch::Ambiguous(candidates) => {
                    if decisions.ambiguous_rule == "use_first_match" {
                        candidates
                            .first()
                            .and_then(|jl| read_json(jl, prep_cache))
                            .and_then(|raw| parse_sidecar_raw(&raw, &entry.logical_path, decisions))
                    } else {
                        None
                    }
                }
                DetailedMatch::Missing => {
                    match decisions.missing_date_rule.as_str() {
                        "skip" => {
                            skipped_count.fetch_add(1, Ordering::Relaxed);
                            return None;
                        }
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
                let Ok(entries) = archive.entries() else {
                    return;
                };

                let mut remaining = plan.len();
                for (entry_index, entry_res) in entries.enumerate() {
                    if cancel_ref.is_cancelled() || remaining == 0 {
                        break;
                    }
                    let Ok(mut tar_entry) = entry_res else {
                        continue;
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
            });
        }

        // ExifWorker pool for Disk/ZIP jobs + extracted TGZ metadata writes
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
                            &meta_ref,
                            &errors_ref,
                        );
                        let _ = task.header;
                        finalize_job_outputs(
                            job,
                            &task.dest,
                            metadata_ok,
                            wrote_meta,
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

                        match &job.entry.source {
                            EntrySource::Disk(src_path) => {
                                match job
                                    .entry
                                    .read_prefix(EXIF_HEADER_READ_BYTES, &mut zip_cache)
                                {
                                    Ok(header) if !header.is_empty() => {
                                        let (preserve_exif, effective_ts) =
                                            resolve_dest_timestamp(job, &header);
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
                                                        m.can_skip_exiftool(&dest, &header, dec_ref)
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
                                                    src_path, &dest, meta, dec_ref,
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
                                            } else if let Err(e) = fs::copy(src_path, &dest) {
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
                                                        &meta_ref,
                                                        &errors_ref,
                                                    );
                                                    metadata_ok = ok;
                                                    wrote_meta = wrote;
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
                                        let (_, effective_ts) = resolve_dest_timestamp(job, header);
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
                            &meta_ref,
                            &errors_ref,
                        );
                        let _ = task.header;
                        finalize_job_outputs(
                            job,
                            &task.dest,
                            metadata_ok,
                            wrote_meta,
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

    // Flush & sync checkpoint durability before releasing handle (required on Windows before deletion)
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
    })
}
