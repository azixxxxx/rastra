//! Event-driven condvar wakeup signal shared between background GUI workers and the main UI loop (`O2.2`).

use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Race-free latched wakeup signal so any background worker can wake the UI thread immediately
/// without polling or busy-spinning.
#[derive(Default)]
pub(crate) struct WakeSignal {
    notified: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Wake the UI thread immediately (latched so notifications before `wait_timeout` are never lost).
    pub(crate) fn notify(&self) {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        *flag = true;
        self.cv.notify_one();
    }

    /// Block until notified or `timeout` elapses. Returns `true` if woken by a notification.
    pub(crate) fn wait_timeout(&self, timeout: Duration) -> bool {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        if *flag {
            *flag = false;
            return true;
        }
        if timeout.is_zero() {
            return false;
        }
        let (mut next, _) = self
            .cv
            .wait_timeout(flag, timeout)
            .unwrap_or_else(|e| e.into_inner());
        let woke = *next;
        *next = false;
        woke
    }

    /// Consume any latched notification without blocking.
    pub(crate) fn take(&self) -> bool {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        let was = *flag;
        *flag = false;
        was
    }
}
