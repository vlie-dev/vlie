// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Admission and progress rate windows for MCP sessions and evaluations.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const RATE_WINDOW: Duration = Duration::from_secs(1);
/// Request-local progress may be frequent inside a file or query loop.
const MAX_PROGRESS_PER_WINDOW: usize = 16;

/// A fixed notification or admission window, independent of pending calls.
#[derive(Clone, Copy)]
pub struct RateWindow {
    started: Instant,
    attempts: usize,
}

impl RateWindow {
    /// Start an empty fixed one-second window.
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            attempts: 0,
        }
    }

    /// Try to admit another event, renewing the window at its boundary.
    pub fn take(&mut self, now: Instant, capacity: usize) -> bool {
        if now.duration_since(self.started) >= RATE_WINDOW {
            *self = Self::new(now);
        }
        if self.attempts >= capacity {
            return false;
        }
        self.attempts += 1;
        true
    }
}

/// Progress from a single evaluation. Only transmitted values advance
/// the monotonic cursor.
#[derive(Clone, Copy)]
pub struct ProgressWindow {
    previous: Option<u64>,
    rate: RateWindow,
}

impl ProgressWindow {
    /// Start a progress window for one evaluation.
    pub fn new(now: Instant) -> Self {
        Self {
            previous: None,
            rate: RateWindow::new(now),
        }
    }

    /// Emit the next increasing progress value if the rate budget permits.
    pub fn frame(
        &mut self,
        token: &Value,
        completed: u64,
        total: Option<u64>,
        now: Instant,
    ) -> Option<Value> {
        if self.previous.is_some_and(|last| completed <= last)
            || !self.rate.take(now, MAX_PROGRESS_PER_WINDOW)
        {
            return None;
        }
        self.previous = Some(completed);
        let mut params = json!({"progressToken":token,"progress":completed});
        if let Some(total) = total {
            params["total"] = json!(total);
        }
        Some(json!({"jsonrpc":"2.0","method":"notifications/progress","params":params}))
    }
}

/// Monotonic time for the reader's admission windows.
pub(crate) fn admission_now() -> Instant {
    #[cfg(feature = "test-utils")]
    if let Some(now) = ADMISSION_CLOCK.with_borrow(|clock| clock.as_ref().map(|clock| clock())) {
        return now;
    }
    Instant::now()
}

#[cfg(feature = "test-utils")]
type AdmissionClock = Box<dyn Fn() -> Instant>;

#[cfg(feature = "test-utils")]
thread_local! {
    static ADMISSION_CLOCK: std::cell::RefCell<Option<AdmissionClock>> = const {
        std::cell::RefCell::new(None)
    };
}

/// Run the actual reader with deterministic monotonic time for admissions.
/// The test clock is scoped to the reader thread and restored on unwind.
#[cfg(feature = "test-utils")]
pub fn with_admission_clock<T>(
    clock: impl Fn() -> Instant + 'static,
    read: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<AdmissionClock>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ADMISSION_CLOCK.replace(self.0.take());
        }
    }
    let _restore = Restore(ADMISSION_CLOCK.replace(Some(Box::new(clock))));
    read()
}
