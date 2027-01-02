// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Counted [`DebounceTimer`] substitute for `vlie-lsp-delivery` unit tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use vlie_lsp_delivery::{DebounceTimer, TokioDebounceTimer};

/// [`DebounceTimer`] substitute delegating to [`TokioDebounceTimer`] while
/// counting how many timer tasks were spawned and recording their debounce
/// delay.
#[derive(Default)]
pub struct CountingDebounceTimer {
    spawns: AtomicUsize,
    last_delay: Mutex<Option<Duration>>,
}

impl CountingDebounceTimer {
    /// Creates a new counting debounce timer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of timer tasks spawned through [`DebounceTimer::spawn_debounce`].
    pub fn spawn_count(&self) -> usize {
        self.spawns.load(Ordering::Acquire)
    }

    /// Delay passed to the most recent [`DebounceTimer::spawn_debounce`] call.
    pub fn last_delay(&self) -> Option<Duration> {
        *self.last_delay.lock()
    }
}

impl DebounceTimer for CountingDebounceTimer {
    fn spawn_debounce(
        &self,
        delay: Duration,
        resets: tokio::sync::watch::Receiver<u64>,
        on_elapsed: Box<dyn Fn(u64) -> bool + Send + Sync>,
    ) {
        self.spawns.fetch_add(1, Ordering::AcqRel);
        *self.last_delay.lock() = Some(delay);
        TokioDebounceTimer.spawn_debounce(delay, resets, on_elapsed);
    }
}
