//! Cooperative cancellation primitive used like Go's `context.Context` cancel.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Cancel {
    state: Arc<(Mutex<bool>, Condvar)>,
}

impl Default for Cancel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cancel {
    pub fn new() -> Self {
        Self {
            state: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    pub fn cancel(&self) {
        let (m, cv) = &*self.state;
        let mut locked = m.lock().unwrap_or_else(|e| e.into_inner());
        if !*locked {
            *locked = true;
            cv.notify_all();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        let (m, _) = &*self.state;
        *m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits up to `dur`; returns true if cancelled (woken immediately).
    pub fn wait_timeout(&self, dur: Duration) -> bool {
        let (m, cv) = &*self.state;
        let locked = m.lock().unwrap_or_else(|e| e.into_inner());
        if *locked {
            return true;
        }
        let (guard, _) = cv
            .wait_timeout(locked, dur)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }

    pub fn sleep(&self, dur: Duration) -> bool {
        self.wait_timeout(dur)
    }
}
