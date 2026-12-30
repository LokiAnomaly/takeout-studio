use crate::archive::{self, EntrySource, ZipCache};
use crate::checkpoint::{self, CheckpointWriter};
use crate::dates;
use crate::models::{ProcessErrorItem, ReviewDecisions};
use crate::processor::cancel::CancelToken;
use crate::processor::exiftool::{ExifWorker, MetadataWriteOutcome};
use crate::processor::output::{
    compute_desired_dest, ensure_parent_dir, materialize_album_links, reserve_unique_dest,
};
use crate::processor::paths;
use crate::processor::plan::ExportJob;
use crate::processor::progress::ProgressCtx;
use crate::processor::queue::{ReaderGuard, TgzPostTask, TgzQueue};
use crate::timezone::{self, ResolvedTimestamp};
use flate2::read::GzDecoder;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tar::Archive as TarArchive;

const EXIF_HEADER_READ_BYTES: usize = 65_536;
const IO_BUF_CAPACITY: usize = 256 * 1024;

pub(crate) struct ExportRuntime<'a> {
    pub(crate) out_root: &'a Path,
    pub(crate) decisions: &'a ReviewDecisions,
    pub(crate) cancel: &'a CancelToken,
    pub(crate) exported_count: &'a AtomicU64,
    pub(crate) metadata_written: &'a AtomicU64,
    pub(crate) skipped_count: &'a AtomicU64,
    pub(crate) hardlinks_created: &'a AtomicU64,
    pub(crate) album_copies_fallback: &'a AtomicU64,
    pub(crate) errors: &'a Mutex<Vec<ProcessErrorItem>>,
    pub(crate) reserved_dests: &'a Mutex<HashSet<String>>,
    pub(crate) created_dirs: &'a Mutex<HashSet<PathBuf>>,
    pub(crate) checkpoint_writer: &'a CheckpointWriter,
    pub(crate) ckpt_err_logged: &'a AtomicBool,
}

impl<'a> ExportRuntime<'a> {
    fn push_error(&self, file: impl Into<String>, reason: impl Into<String>) {
        self.errors.lock().unwrap().push(ProcessErrorItem {
            file: file.into(),
            reason: reason.into(),
        });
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

    fn prepare_dest_for_header(&self, job: &ExportJob, header: &[u8]) -> io::Result<PathBuf> {
        let (_, effective_ts) = Self::resolve_dest_timestamp(job, header);
        let ext_override = if self.decisions.fix_wrong_extensions {
            archive::detect_wrong_extension(&job.entry.logical_path, header)
        } else {
            None
        };
        let desired = compute_desired_dest(
            &job.entry.logical_path,
            self.out_root,
            effective_ts.as_ref(),
            self.decisions,
            ext_override,
        );
        let dest = reserve_unique_dest(desired, self.reserved_dests);
        ensure_parent_dir(&dest, self.created_dirs)?;
        Ok(dest)
    }

    fn record_checkpoint_state(
        &self,
        key: &str,
        dest: &Path,
        metadata_done: bool,
        metadata_written: bool,
        album_links_done: bool,
        hardlinks: u64,
    ) {
        if let Err(e) = self.checkpoint_writer.record_state(
            key,
            self.out_root,
            dest,
            metadata_done,
            metadata_written,
            album_links_done,
            hardlinks,
        ) && !self.ckpt_err_logged.swap(true, Ordering::SeqCst)
        {
            self.push_error(
                checkpoint::CHECKPOINT_FILENAME,
                format!("Checkpoint write failed (resume may be incomplete): {}", e),
            );
        }
    }

    fn finalize_job_outputs(
        &self,
        job: &ExportJob,
        dest: &Path,
        metadata_done: bool,
        wrote_meta: bool,
        already_linked: bool,
        is_retry: bool,
    ) {
        let (links_ok, total_created) = if already_linked {
            (true, job.album_links.len() as u64)
        } else {
            let link_outcome = materialize_album_links(
                dest,
                &job.album_links,
                self.out_root,
                self.decisions,
                self.reserved_dests,
                self.created_dirs,
                self.hardlinks_created,
                self.album_copies_fallback,
                is_retry,
            );
            let ok = link_outcome.failed.is_empty();
            if !ok {
                let mut err_guard = self.errors.lock().unwrap();
                for (failed_dest, reason) in link_outcome.failed {
                    err_guard.push(ProcessErrorItem {
                        file: failed_dest.to_string_lossy().into_owned(),
                        reason,
                    });
                }
            }
            (ok, link_outcome.total_created)
        };

        self.record_checkpoint_state(
            &job.checkpoint_key,
            dest,
            metadata_done,
            wrote_meta,
            links_ok,
            total_created,
        );
    }

    fn apply_in_place_metadata(
        &self,
        job: &ExportJob,
        dest: &Path,
        effective_ts: Option<&ResolvedTimestamp>,
        exif_worker: &mut Option<ExifWorker>,
    ) -> (bool, bool) {
        match (&job.metadata, exif_worker.as_mut()) {
            (Some(meta), Some(worker)) => {
                if meta.fallback_only && worker.has_embedded_date(dest, self.cancel) {
                    return (true, false);
                }
                match worker.write_metadata_in_place(dest, meta, self.decisions, self.cancel) {
                    MetadataWriteOutcome::Written => {
                        #[cfg(target_os = "macos")]
                        if let Some(t) = effective_ts {
                            paths::apply_os_file_times(dest, t);
                        }
                        self.metadata_written.fetch_add(1, Ordering::Relaxed);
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
                        self.push_error(&job.file_name, reason);
                        (false, false)
                    }
                }
            }
            (Some(meta), None) if meta.has_writable_fields(self.decisions) => {
                if let Some(t) = effective_ts {
                    paths::apply_os_file_times(dest, t);
                }
                self.push_error(
                    &job.file_name,
                    "ExifTool is not available; file was copied without writing metadata",
                );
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

    /// Unified post-extraction metadata + finalize pipeline for ZIP and Disk fallback writes.
    fn finish_extracted_file(
        &self,
        job: &ExportJob,
        dest: &Path,
        header: &[u8],
        exif_worker: &mut Option<ExifWorker>,
    ) {
        let mut metadata_ok = true;
        let mut wrote_meta = false;

        let (preserve_exif, effective_ts) = Self::resolve_dest_timestamp(job, header);
        let needs_exif = !preserve_exif
            && job
                .metadata
                .as_ref()
                .map(|m| m.has_writable_fields(self.decisions))
                .unwrap_or(false);
        let smart_skip = !preserve_exif
            && job
                .metadata
                .as_ref()
                .map(|m| m.can_skip_exiftool(dest, header, self.decisions))
                .unwrap_or(false);

        if smart_skip {
            if let Some(ref t) = effective_ts {
                paths::apply_os_file_times(dest, t);
            }
            self.metadata_written.fetch_add(1, Ordering::Relaxed);
            wrote_meta = true;
        } else if needs_exif {
            let (ok, wrote) =
                self.apply_in_place_metadata(job, dest, effective_ts.as_ref(), exif_worker);
            metadata_ok = ok;
            wrote_meta = wrote;
        }

        self.finalize_job_outputs(job, dest, metadata_ok, wrote_meta, false, false);
    }

    fn run_retry_job(&self, job: &ExportJob, exif_worker: &mut Option<ExifWorker>) {
        let Some(ref retry) = job.retry_state else {
            return;
        };
        let dest = &retry.existing_dest;
        let mut metadata_ok = retry.metadata_done;
        let mut wrote_meta = retry.metadata_written;

        if !retry.metadata_done {
            let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
            let needs_exif = job
                .metadata
                .as_ref()
                .map(|m| m.has_writable_fields(self.decisions))
                .unwrap_or(false);
            if needs_exif {
                let (ok, wrote) = self.apply_in_place_metadata(job, dest, ts, exif_worker);
                metadata_ok = ok;
                wrote_meta = wrote;
            } else {
                metadata_ok = true;
            }
        }

        self.finalize_job_outputs(
            job,
            dest,
            metadata_ok,
            wrote_meta,
            retry.album_links_done,
            true,
        );
    }

    fn run_disk_job(
        &self,
        job: &ExportJob,
        src_path: &Path,
        zip_cache: &mut ZipCache,
        exif_worker: &mut Option<ExifWorker>,
    ) {
        let header = match job.entry.read_prefix(EXIF_HEADER_READ_BYTES, zip_cache) {
            Ok(h) if !h.is_empty() => h,
            _ => {
                if self.decisions.skip_corrupted {
                    self.skipped_count.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.push_error(&job.file_name, "Unreadable or corrupted file");
                }
                return;
            }
        };

        let (mut preserve_exif, effective_ts) = Self::resolve_dest_timestamp(job, &header);
        if !preserve_exif
            && job.metadata.as_ref().is_some_and(|m| m.fallback_only)
            && let Some(worker) = exif_worker.as_mut()
            && worker.has_embedded_date(src_path, self.cancel)
        {
            preserve_exif = true;
        }

        let ext_override = if self.decisions.fix_wrong_extensions {
            archive::detect_wrong_extension(&job.entry.logical_path, &header)
        } else {
            None
        };
        let desired = compute_desired_dest(
            &job.entry.logical_path,
            self.out_root,
            effective_ts.as_ref(),
            self.decisions,
            ext_override,
        );
        let dest = reserve_unique_dest(desired, self.reserved_dests);

        if let Err(e) = ensure_parent_dir(&dest, self.created_dirs) {
            self.push_error(&job.file_name, format!("Could not create folder: {}", e));
            return;
        }

        let needs_exif = !preserve_exif
            && job
                .metadata
                .as_ref()
                .map(|m| m.has_writable_fields(self.decisions))
                .unwrap_or(false);
        let smart_skip = !preserve_exif
            && job
                .metadata
                .as_ref()
                .map(|m| m.can_skip_exiftool(&dest, &header, self.decisions))
                .unwrap_or(false);

        let mut copied_via_exiftool = false;
        let mut metadata_ok = true;
        let mut wrote_meta = false;

        if needs_exif
            && !smart_skip
            && ext_override.is_none()
            && let (Some(meta), Some(worker)) = (&job.metadata, exif_worker.as_mut())
        {
            match worker.write_metadata_to_output(
                src_path,
                &dest,
                meta,
                self.decisions,
                self.cancel,
            ) {
                MetadataWriteOutcome::Written => {
                    #[cfg(target_os = "macos")]
                    if let Some(ref t) = effective_ts {
                        paths::apply_os_file_times(&dest, t);
                    }
                    copied_via_exiftool = true;
                    wrote_meta = true;
                    self.exported_count.fetch_add(1, Ordering::Relaxed);
                    self.metadata_written.fetch_add(1, Ordering::Relaxed);
                }
                MetadataWriteOutcome::AlreadyCorrect => {
                    if let Some(ref t) = effective_ts {
                        paths::apply_os_file_times(&dest, t);
                    }
                    copied_via_exiftool = true;
                    self.exported_count.fetch_add(1, Ordering::Relaxed);
                }
                MetadataWriteOutcome::Failed(reason) => {
                    metadata_ok = false;
                    self.push_error(&job.file_name, reason);
                }
            }
        }

        if copied_via_exiftool {
            self.finalize_job_outputs(job, &dest, metadata_ok, wrote_meta, false, false);
            return;
        }

        if let Err(e) = archive::atomic_copy_file(src_path, &dest) {
            self.push_error(&job.file_name, format!("Export failed: {}", e));
            return;
        }
        self.exported_count.fetch_add(1, Ordering::Relaxed);

        if smart_skip {
            if let Some(ref t) = effective_ts {
                paths::apply_os_file_times(&dest, t);
            }
            self.metadata_written.fetch_add(1, Ordering::Relaxed);
            wrote_meta = true;
        } else if needs_exif && ext_override.is_some() {
            let (ok, wrote) =
                self.apply_in_place_metadata(job, &dest, effective_ts.as_ref(), exif_worker);
            metadata_ok = ok;
            wrote_meta = wrote;
        } else if needs_exif && exif_worker.is_none() && metadata_ok {
            if let Some(ref t) = effective_ts {
                paths::apply_os_file_times(&dest, t);
            }
            metadata_ok = false;
            self.push_error(
                &job.file_name,
                "ExifTool is not available; file was copied without writing metadata",
            );
        } else if !preserve_exif && let Some(ref t) = effective_ts {
            paths::apply_os_file_times(&dest, t);
        }

        self.finalize_job_outputs(job, &dest, metadata_ok, wrote_meta, false, false);
    }

    fn run_zip_job(
        &self,
        job: &ExportJob,
        zip_cache: &mut ZipCache,
        exif_worker: &mut Option<ExifWorker>,
    ) {
        let stream_res =
            job.entry
                .stream_zip_with_header(EXIF_HEADER_READ_BYTES, zip_cache, |header| {
                    self.prepare_dest_for_header(job, header)
                });

        match stream_res {
            Ok((dest, header)) => {
                self.exported_count.fetch_add(1, Ordering::Relaxed);
                self.finish_extracted_file(job, &dest, &header, exif_worker);
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if self.decisions.skip_corrupted {
                    self.skipped_count.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.push_error(&job.file_name, "Unreadable or corrupted ZIP entry");
                }
            }
            Err(e) => {
                self.push_error(&job.file_name, format!("Export failed: {}", e));
            }
        }
    }

    fn run_tgz_post_task(
        &self,
        job: &ExportJob,
        task: TgzPostTask,
        exif_worker: &mut Option<ExifWorker>,
    ) {
        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
        let (metadata_ok, wrote_meta) =
            self.apply_in_place_metadata(job, &task.dest, ts, exif_worker);
        let _ = task.header;
        self.finalize_job_outputs(job, &task.dest, metadata_ok, wrote_meta, false, false);
    }

    /// Streams a single `.tgz` / `.tar.gz` archive sequentially, writing files atomically
    /// and enqueueing metadata writes onto the bounded `TgzQueue`.
    pub(crate) fn run_tgz_reader(
        &self,
        tgz_path: &Path,
        plan: &HashMap<usize, usize>,
        jobs: &[ExportJob],
        tgz_queue: &Arc<TgzQueue>,
        progress: &ProgressCtx<'_>,
    ) {
        let _guard = ReaderGuard(tgz_queue);

        let file = match File::open(tgz_path) {
            Ok(f) => f,
            Err(e) => {
                self.push_error(
                    tgz_path.to_string_lossy().into_owned(),
                    format!("Cannot open TGZ: {}", e),
                );
                return;
            }
        };
        let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
        let gz = GzDecoder::new(reader);
        let mut archive = TarArchive::new(gz);
        let entries = match archive.entries() {
            Ok(e) => e,
            Err(e) => {
                self.push_error(
                    tgz_path.to_string_lossy().into_owned(),
                    format!("Cannot read TGZ entries: {}", e),
                );
                return;
            }
        };

        let mut remaining = plan.len();
        for (entry_index, entry_res) in entries.enumerate() {
            if self.cancel.is_cancelled() || remaining == 0 {
                break;
            }
            let mut tar_entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    self.push_error(
                        tgz_path.to_string_lossy().into_owned(),
                        format!("Corrupted TGZ entry #{}: {}", entry_index, err),
                    );
                    break;
                }
            };
            let Some(&job_idx) = plan.get(&entry_index) else {
                continue;
            };
            remaining -= 1;

            let job = &jobs[job_idx];
            let entry_size = tar_entry.size();

            let stream_res = archive::stream_tar_entry_with_header(
                &mut tar_entry,
                entry_size,
                EXIF_HEADER_READ_BYTES,
                |header| self.prepare_dest_for_header(job, header),
            );

            match stream_res {
                Ok((dest, header)) => {
                    self.exported_count.fetch_add(1, Ordering::Relaxed);

                    let (preserve_exif, effective_ts) = Self::resolve_dest_timestamp(job, &header);
                    let needs_exif = !preserve_exif
                        && job
                            .metadata
                            .as_ref()
                            .map(|m| m.has_writable_fields(self.decisions))
                            .unwrap_or(false);
                    let smart_skip = !preserve_exif
                        && job
                            .metadata
                            .as_ref()
                            .map(|m| m.can_skip_exiftool(&dest, &header, self.decisions))
                            .unwrap_or(false);

                    if needs_exif && !smart_skip {
                        self.record_checkpoint_state(
                            &job.checkpoint_key,
                            &dest,
                            false,
                            false,
                            job.album_links.is_empty(),
                            0,
                        );
                        if !tgz_queue.push(TgzPostTask {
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
                            self.metadata_written.fetch_add(1, Ordering::Relaxed);
                        }
                        self.finalize_job_outputs(job, &dest, true, smart_skip, false, false);
                        progress.record(job.entry.size, &job.file_name);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    if self.decisions.skip_corrupted {
                        self.skipped_count.fetch_add(1, Ordering::Relaxed);
                    } else {
                        self.push_error(&job.file_name, "Unreadable or corrupted TGZ entry");
                    }
                    progress.record(job.entry.size, &job.file_name);
                }
                Err(e) => {
                    self.push_error(&job.file_name, format!("Export failed: {}", e));
                    progress.record(job.entry.size, &job.file_name);
                }
            }
        }

        if remaining > 0 && !self.cancel.is_cancelled() {
            self.push_error(
                tgz_path.to_string_lossy().into_owned(),
                format!(
                    "TGZ archive ended early ({} planned {} could not be extracted)",
                    remaining,
                    if remaining == 1 { "file" } else { "files" }
                ),
            );
        }
    }

    /// Main worker loop handling in-place retries, Disk/ZIP jobs, and queued TGZ metadata writes.
    pub(crate) fn run_worker_loop(
        &self,
        resource_dir: Option<PathBuf>,
        jobs: &[ExportJob],
        disk_zip_indices: &[usize],
        next_dz_idx: &AtomicUsize,
        tgz_queue: &TgzQueue,
        progress: &ProgressCtx<'_>,
    ) {
        let mut exif_worker = ExifWorker::spawn(resource_dir);
        let mut zip_cache = ZipCache::new();

        loop {
            if self.cancel.is_cancelled() {
                break;
            }

            if let Some(task) = tgz_queue.try_pop() {
                let job = &jobs[task.job_idx];
                self.run_tgz_post_task(job, task, &mut exif_worker);
                progress.record(job.entry.size, &job.file_name);
                continue;
            }

            let dz_pos = next_dz_idx.fetch_add(1, Ordering::Relaxed);
            if dz_pos < disk_zip_indices.len() {
                let job = &jobs[disk_zip_indices[dz_pos]];
                if job.retry_state.is_some() {
                    self.run_retry_job(job, &mut exif_worker);
                } else {
                    match &job.entry.source {
                        EntrySource::Disk(src_path) => {
                            self.run_disk_job(job, src_path, &mut zip_cache, &mut exif_worker);
                        }
                        EntrySource::Zip { .. } => {
                            self.run_zip_job(job, &mut zip_cache, &mut exif_worker);
                        }
                        EntrySource::Tgz { .. } => {}
                    }
                }
                progress.record(job.entry.size, &job.file_name);
                continue;
            }

            if let Some(task) = tgz_queue.wait_pop_or_done() {
                let job = &jobs[task.job_idx];
                self.run_tgz_post_task(job, task, &mut exif_worker);
                progress.record(job.entry.size, &job.file_name);
            } else {
                break;
            }
        }

        if let Some(worker) = exif_worker {
            worker.shutdown();
        }
    }
}
