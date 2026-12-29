use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Per-export cancellation token shared across archive readers, ExifTool workers,
/// and bounded queues for a single export session.
#[derive(Clone, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Tauri-managed state tracking the currently active export session's cancellation token.
/// Never held across `.await` points.
#[derive(Default)]
pub struct ExportCancelState {
    active: Arc<Mutex<Option<(u64, CancelToken)>>>,
    next_id: AtomicU64,
}

impl ExportCancelState {
    /// Registers a fresh export session and returns its isolated `CancelToken`
    /// along with an RAII guard that clears the active entry on completion or panic.
    pub fn begin_session(&self) -> (CancelToken, SessionGuard) {
        let session_id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let token = CancelToken::new();

        if let Ok(mut guard) = self.active.lock() {
            *guard = Some((session_id, token.clone()));
        }

        (
            token,
            SessionGuard {
                session_id,
                active: Arc::clone(&self.active),
            },
        )
    }

    /// Signals cancellation on the active export session, if one is running.
    pub fn cancel_active(&self) -> bool {
        if let Ok(guard) = self.active.lock() {
            if let Some((_, token)) = guard.as_ref() {
                token.cancel();
                return true;
            }
        }
        false
    }
}

pub struct SessionGuard {
    session_id: u64,
    active: Arc<Mutex<Option<(u64, CancelToken)>>>,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active.lock() {
            if guard.as_ref().is_some_and(|(id, _)| *id == self.session_id) {
                *guard = None;
            }
        }
    }
}