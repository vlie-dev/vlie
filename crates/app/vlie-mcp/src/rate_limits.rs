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
