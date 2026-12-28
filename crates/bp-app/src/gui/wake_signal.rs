//! Event-driven condvar wakeup signal shared between background GUI workers and the main UI loop (`O2.2`).

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Race-free latched wakeup signal so any background worker can wake the single UI-thread waiter
/// immediately without polling, busy-spinning, or spurious-wakeup early returns.
#[derive(Default)]
pub(crate) struct WakeSignal {
    notified: Mutex<bool>,
    cv: Condvar,
}

impl WakeSignal {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Wake waiting thread(s) immediately (latched so notifications before `wait_timeout` are never lost).
    pub(crate) fn notify(&self) {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        *flag = true;
        self.cv.notify_all();
    }

    /// Block until notified or `timeout` elapses. Returns `true` if woken by a notification.
    /// Loops across spurious condvar wakeups until either notified or the deadline expires.
    pub(crate) fn wait_timeout(&self, timeout: Duration) -> bool {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        if *flag {
            *flag = false;
            return true;
        }
        if timeout.is_zero() {
            return false;
        }
        let deadline = Instant::now().checked_add(timeout);
        loop {
            let remaining = match deadline {
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return false;
                    }
                    dl.saturating_duration_since(now)
                }
                None => Duration::from_secs(3600),
            };
            let (next, _) = self
                .cv
                .wait_timeout(flag, remaining)
                .unwrap_or_else(|e| e.into_inner());
            flag = next;
            if *flag {
                *flag = false;
                return true;
            }
        }
    }

    /// Consume any latched notification without blocking.
    pub(crate) fn take(&self) -> bool {
        let mut flag = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        let was = *flag;
        *flag = false;
        was
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn notify_before_wait_is_latched_and_consumes_once() {
        let sig = WakeSignal::new();
        sig.notify();
        assert!(sig.wait_timeout(Duration::ZERO));
        assert!(!sig.wait_timeout(Duration::ZERO));
        assert!(!sig.take());
    }

    #[test]
    fn take_consumes_latched_signal_without_blocking() {
        let sig = WakeSignal::new();
        assert!(!sig.take());
        sig.notify();
        assert!(sig.take());
        assert!(!sig.take());
    }

    #[test]
    fn wait_timeout_handles_spurious_wakeup_and_waits_full_deadline() {
        let sig = Arc::new(WakeSignal::new());
        let sig_bg = Arc::clone(&sig);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            // Simulate spurious condvar wakeup without setting `notified = true`.
            sig_bg.cv.notify_all();
        });
        let start = Instant::now();
        let woken = sig.wait_timeout(Duration::from_millis(90));
        let elapsed = start.elapsed();
        t.join().unwrap();
        assert!(!woken, "spurious wakeup must not report notified=true");
        assert!(
            elapsed >= Duration::from_millis(75),
            "spurious wakeup returned too early: {elapsed:?}"
        );
    }

    #[test]
    fn cross_thread_notify_wakes_waiter_promptly() {
        let sig = Arc::new(WakeSignal::new());
        let sig_bg = Arc::clone(&sig);
        let start = Instant::now();
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            sig_bg.notify();
        });
        let woken = sig.wait_timeout(Duration::from_secs(2));
        let elapsed = start.elapsed();
        t.join().unwrap();
        assert!(woken, "expected wait_timeout to wake on notify()");
        assert!(
            elapsed < Duration::from_secs(1),
            "wait_timeout stalled despite notify(): {elapsed:?}"
        );
    }
}
