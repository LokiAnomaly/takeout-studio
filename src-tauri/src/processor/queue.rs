use crate::processor::cancel::CancelToken;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub(crate) struct TgzPostTask {
    pub(crate) job_idx: usize,
    pub(crate) dest: PathBuf,
    pub(crate) header: Vec<u8>,
}

struct TgzQueueState {
    items: VecDeque<TgzPostTask>,
    active_readers: usize,
}

/// Bounded deadlock-free Condvar queue for `.tgz` reader -> ExifWorker handoff.
pub(crate) struct TgzQueue {
    state: Mutex<TgzQueueState>,
    cvar: Condvar,
    cap: usize,
    cancel: CancelToken,
}

impl TgzQueue {
    pub(crate) fn new(active_readers: usize, cap: usize, cancel: CancelToken) -> Self {
        Self {
            state: Mutex::new(TgzQueueState {
                items: VecDeque::new(),
                active_readers,
            }),
            cvar: Condvar::new(),
            cap: cap.max(2),
            cancel,
        }
    }

    pub(crate) fn push(&self, task: TgzPostTask) -> bool {
        let mut guard = self.state.lock().unwrap();
        while guard.items.len() >= self.cap && !self.cancel.is_cancelled() {
            guard = self
                .cvar
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap()
                .0;
        }
        if self.cancel.is_cancelled() {
            return false;
        }
        guard.items.push_back(task);
        self.cvar.notify_one();
        true
    }

    pub(crate) fn try_pop(&self) -> Option<TgzPostTask> {
        let mut guard = self.state.lock().unwrap();
        let item = guard.items.pop_front();
        if item.is_some() {
            self.cvar.notify_all();
        }
        item
    }

    pub(crate) fn wait_pop_or_done(&self) -> Option<TgzPostTask> {
        let mut guard = self.state.lock().unwrap();
        loop {
            if self.cancel.is_cancelled() {
                return None;
            }
            if let Some(item) = guard.items.pop_front() {
                self.cvar.notify_all();
                return Some(item);
            }
            if guard.active_readers == 0 {
                return None;
            }
            guard = self
                .cvar
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap()
                .0;
        }
    }

    pub(crate) fn finish_reader(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.active_readers = guard.active_readers.saturating_sub(1);
        self.cvar.notify_all();
    }
}

pub(crate) struct ReaderGuard<'a>(pub(crate) &'a TgzQueue);

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        self.0.finish_reader();
    }
}
