mod cancel;
mod execute;
mod exiftool;
mod metadata;
mod output;
mod paths;
mod plan;
mod progress;
mod queue;

pub use cancel::{CancelToken, ExportCancelState};
pub use plan::classify_sources;
pub use progress::{ProgressSink, TauriProgressSink};

#[cfg(test)]
pub use exiftool::validate_exiftool_args;
#[cfg(test)]
pub use output::create_album_hardlink;
#[cfg(test)]
pub use paths::validate_source_dest_overlap;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use paths::apply_os_file_times;

use crate::archive::{self, EntrySource};
use crate::checkpoint::{self, CheckpointWriter, DoneEntry, OutputDirLock};
use crate::models::{
    AlbumMode, DuplicateRule, PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport,
    ReviewDecisions,
};
use execute::ExportRuntime;
use output::reservation_key;
use progress::{PER_FILE_WORK_OVERHEAD, ProgressCtx};
use queue::TgzQueue;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use sysinfo::Disks;
use tauri::AppHandle;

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
    paths::validate_source_dest_overlap(source_paths, output_path)?;

    let out_root = Path::new(output_path);
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create output folder: {}", e))?;

    // Exclusive cross-process lock on the destination folder
    let _dir_lock = OutputDirLock::acquire(out_root)?;

    // Sweep any stale `.ts-part-*` or `*_exiftool_tmp` files from an earlier crash or cancel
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

    // 1. Load & validate checkpoint state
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

    // 2. Collect sources & build the explicit ExportPlan
    let need_dedup_groups = decisions.duplicate_rule == DuplicateRule::KeepFirst
        || decisions.album_mode == AlbumMode::Hardlink;
    let collected = archive::collect_sources(source_paths, false, need_dedup_groups)?;
    let export_plan = plan::build_export_plan(
        collected,
        out_root,
        decisions,
        &fully_resumed_keys,
        &partial_by_key,
        sink,
        cancel,
    );

    if cancel.is_cancelled() {
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: export_plan.skipped_count,
            hardlinks_created: 0,
            album_copies_fallback: 0,
            resumed_count: export_plan.resumed_count,
            cancelled: true,
            errors: Vec::new(),
            warnings: export_plan.warnings,
        });
    }

    let jobs = export_plan.jobs;
    let total = jobs.len() as u64;
    if total == 0 {
        checkpoint::remove_checkpoint(out_root);
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: export_plan.skipped_count,
            hardlinks_created: 0,
            album_copies_fallback: 0,
            resumed_count: export_plan.resumed_count,
            cancelled: false,
            errors: Vec::new(),
            warnings: export_plan.warnings,
        });
    }

    // 3. Partition jobs for Disk/ZIP/retry workers vs. sequential TGZ readers
    let checkpoint_writer = CheckpointWriter::open_with_seed(out_root, &config_hash, &seed_entries)
        .map_err(|e| format!("Cannot initialize export checkpoint: {}", e))?;
    let ckpt_err_logged = AtomicBool::new(false);

    let total_bytes: u64 = jobs.iter().map(|j| j.entry.size).sum();
    let total_work: u64 = jobs
        .iter()
        .map(|j| j.entry.size.saturating_add(PER_FILE_WORK_OVERHEAD))
        .sum();

    let mut disk_zip_indices: Vec<usize> = Vec::new();
    let mut tgz_plans: HashMap<PathBuf, HashMap<usize, usize>> = HashMap::new();

    for (job_idx, job) in jobs.iter().enumerate() {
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

    let next_dz_idx = AtomicUsize::new(0);
    let completed = AtomicU64::new(0);
    let bytes_processed = AtomicU64::new(0);
    let work_completed = AtomicU64::new(0);
    let last_emit_ms = AtomicU64::new(0);
    let exported_count = AtomicU64::new(0);
    let metadata_written = AtomicU64::new(0);
    let skipped_count = AtomicU64::new(export_plan.skipped_count);
    let hardlinks_created = AtomicU64::new(0);
    let album_copies_fallback = AtomicU64::new(0);
    let errors = Mutex::new(Vec::<ProcessErrorItem>::new());
    let reserved_dests = Mutex::new(initial_reserved);
    let created_dirs = Mutex::new(HashSet::<PathBuf>::new());
    let tgz_queue = Arc::new(TgzQueue::new(
        tgz_plans.len(),
        worker_count * 2,
        cancel.clone(),
    ));
    let started_at = Instant::now();

    let runtime = ExportRuntime {
        out_root,
        decisions,
        cancel,
        exported_count: &exported_count,
        metadata_written: &metadata_written,
        skipped_count: &skipped_count,
        hardlinks_created: &hardlinks_created,
        album_copies_fallback: &album_copies_fallback,
        errors: &errors,
        reserved_dests: &reserved_dests,
        created_dirs: &created_dirs,
        checkpoint_writer: &checkpoint_writer,
        ckpt_err_logged: &ckpt_err_logged,
    };

    let progress = ProgressCtx {
        sink,
        total,
        total_bytes,
        total_work,
        worker_count,
        started_at,
        completed: &completed,
        bytes_processed: &bytes_processed,
        work_completed: &work_completed,
        last_emit_ms: &last_emit_ms,
    };

    // 4. Execute scoped TGZ readers and ExifTool workers
    std::thread::scope(|s| {
        for (tgz_path, plan_map) in &tgz_plans {
            let queue_ref = Arc::clone(&tgz_queue);
            let runtime_ref = &runtime;
            let progress_ref = &progress;
            let jobs_ref = &jobs;
            s.spawn(move || {
                runtime_ref.run_tgz_reader(tgz_path, plan_map, jobs_ref, &queue_ref, progress_ref);
            });
        }

        for _ in 0..worker_count {
            let res_dir = resource_dir.clone();
            let runtime_ref = &runtime;
            let progress_ref = &progress;
            let jobs_ref = &jobs;
            let dz_ref = &disk_zip_indices;
            let next_dz_ref = &next_dz_idx;
            let queue_ref = Arc::clone(&tgz_queue);
            s.spawn(move || {
                runtime_ref.run_worker_loop(
                    res_dir,
                    jobs_ref,
                    dz_ref,
                    next_dz_ref,
                    &queue_ref,
                    progress_ref,
                );
            });
        }
    });

    // 5. Finalize checkpoint durability and build report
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
    let final_errors = errors.into_inner().unwrap_or_default();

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
        resumed_count: export_plan.resumed_count,
        cancelled: was_cancelled,
        errors: final_errors,
        warnings: export_plan.warnings,
    })
}
