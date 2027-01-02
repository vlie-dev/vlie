// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Observational full-parse timing, independent of Salsa results and revisions.

use std::time::{Duration, Instant};

use dashmap::DashMap;
use vlie_core::{ContentHash, FileId};

/// Duration above which a full parse is recorded as slow for observational
/// diagnostics (`SPC-0240`).
const SLOW_PARSE_THRESHOLD: Duration = Duration::from_secs(5);

/// The latest slow full parse of each file, shared by database snapshots.
/// Only untracked consumers may consult these observations.
#[derive(Clone)]
pub struct FullParseObservations {
    slow: DashMap<FileId, ContentHash>,
    elapsed: fn(Instant) -> Duration,
}

impl Default for FullParseObservations {
    fn default() -> Self {
        Self::with_elapsed(|started| started.elapsed())
    }
}

impl FullParseObservations {
    /// Create observations that measure a parse started at the given instant
    /// with `elapsed` in place of the monotonic clock.
    pub fn with_elapsed(elapsed: fn(Instant) -> Duration) -> Self {
        Self {
            slow: DashMap::new(),
            elapsed,
        }
    }

    /// Instrument actual parse execution. Timing has no bearing on the returned value.
    pub fn measure<T>(&self, file: FileId, hash: ContentHash, parse: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let result = parse();
        self.record(file, hash, (self.elapsed)(started));
        result
    }

    /// Record a slow completed parse; a fast reparse cannot erase the observation.
    fn record(&self, file: FileId, hash: ContentHash, duration: Duration) {
        if duration > SLOW_PARSE_THRESHOLD {
            self.slow.insert(file, hash);
        }
    }

    /// Whether this file content has had a slow full parse. Read outside Salsa.
    pub fn is_slow(&self, file: FileId, hash: ContentHash) -> bool {
        self.slow.get(&file).is_some_and(|entry| *entry == hash)
    }

    /// Clear observations for a removed file.
    pub fn remove(&self, file: FileId) {
        self.slow.remove(&file);
    }
}
