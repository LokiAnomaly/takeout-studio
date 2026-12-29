use crate::models::ProcessProgress;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use tauri::{AppHandle, Emitter};

pub(crate) const PER_FILE_WORK_OVERHEAD: u64 = 1_500_000;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 250;

/// Abstraction over progress event emission so the export engine runs identically
/// inside Tauri IPC and headless `cargo test` end-to-end integration tests.
pub trait ProgressSink: Send + Sync {
    fn emit(&self, progress: ProcessProgress);
}

pub struct TauriProgressSink<'a>(pub &'a AppHandle);

impl ProgressSink for TauriProgressSink<'_> {
    fn emit(&self, progress: ProcessProgress) {
        let _ = self.0.emit("process-progress", progress);
    }
}

pub(crate) struct ProgressCtx<'a> {
    pub(crate) sink: &'a dyn ProgressSink,
    pub(crate) total: u64,
    pub(crate) total_bytes: u64,
    pub(crate) total_work: u64,
    pub(crate) worker_count: usize,
    pub(crate) started_at: Instant,
    pub(crate) completed: &'a AtomicU64,
    pub(crate) bytes_processed: &'a AtomicU64,
    pub(crate) work_completed: &'a AtomicU64,
    pub(crate) last_emit_ms: &'a AtomicU64,
}

impl ProgressCtx<'_> {
    pub(crate) fn record(&self, job_size: u64, current_file: &str) {
        let job_work = job_size.saturating_add(PER_FILE_WORK_OVERHEAD);
        let done = self.completed.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes_done = self.bytes_processed.fetch_add(job_size, Ordering::Relaxed) + job_size;
        let work_done = self.work_completed.fetch_add(job_work, Ordering::Relaxed) + job_work;

        let elapsed_ms = self.started_at.elapsed().as_millis() as u64;
        let should_emit = if done == self.total {
            true
        } else {
            let prev = self.last_emit_ms.load(Ordering::Relaxed);
            elapsed_ms.saturating_sub(prev) >= PROGRESS_EMIT_INTERVAL_MS
                && self
                    .last_emit_ms
                    .compare_exchange(prev, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
        };

        if should_emit {
            let elapsed = self.started_at.elapsed().as_secs_f64().max(0.05);
            let fps = done as f64 / elapsed;
            let mbps = (bytes_done as f64 / 1_048_576.0) / elapsed;
            let percent = if self.total_work > 0 {
                ((work_done as f64 / self.total_work as f64) * 100.0).min(100.0)
            } else {
                100.0
            };

            let eta_seconds = if done == self.total {
                Some(0)
            } else if (elapsed >= 2.0 && done >= self.worker_count as u64) || elapsed >= 6.0 {
                let work_rate = work_done as f64 / elapsed;
                let remaining_work = self.total_work.saturating_sub(work_done) as f64;
                if work_rate > 1.0 {
                    Some((remaining_work / work_rate).ceil() as u64)
                } else {
                    None
                }
            } else {
                None
            };

            self.sink.emit(ProcessProgress {
                current: done,
                total: self.total,
                bytes_processed: bytes_done,
                total_bytes: self.total_bytes,
                percent: (percent * 10.0).round() / 10.0,
                current_file: current_file.to_string(),
                stage: "Extracting & writing metadata".into(),
                files_per_sec: (fps * 10.0).round() / 10.0,
                mb_per_sec: (mbps * 10.0).round() / 10.0,
                eta_seconds,
            });
        }
    }
}
