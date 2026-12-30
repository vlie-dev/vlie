// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Observational full-parse timing, independent of Salsa results and revisions.

use std::time::{Duration, Instant};

use dashmap::DashMap;
use vlie_common::{ContentHash, FileId};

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
    /// Create observations with an injectable elapsed-time measurement for tests.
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
    pub fn record(&self, file: FileId, hash: ContentHash, duration: Duration) {
        if duration > SLOW_PARSE_THRESHOLD {
            self.slow.insert(file, hash);
        }
    }

    /// Whether this file content has had a slow full parse. Read outside Salsa.
    pub fn is_slow(&self, file: FileId, hash: ContentHash) -> bool {
        self.slow.get(&file).is_some_and(|entry| *entry == hash)
    }

    pub(crate) fn remove(&self, file: FileId) {
        self.slow.remove(&file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Db as _, VlieDatabase};

    #[test]
    fn parse_observations_records_slow_parses_and_survives_fast_reparse() {
        let slow_obs = FullParseObservations::with_elapsed(|_| Duration::from_secs(6));
        let file = FileId::new(1);
        let h1 = ContentHash::of("class Slow {}");
        let h2 = ContentHash::of("class Other {}");

        let value = slow_obs.measure(file, h1, || 42);
        assert_eq!(value, 42);
        assert!(slow_obs.is_slow(file, h1));
        assert!(!slow_obs.is_slow(file, h2));

        // A fast reparse of the same content must not clear the observation.
        slow_obs.record(file, h1, Duration::from_secs(1));
        assert!(slow_obs.is_slow(file, h1));

        // Removing the file clears its observation.
        slow_obs.remove(file);
        assert!(!slow_obs.is_slow(file, h1));

        // Database clone shares observations; rebuild copies them; remove_file clears them.
        let mut db = VlieDatabase::new();
        db.set_parse_observations(FullParseObservations::with_elapsed(|_| {
            Duration::from_secs(6)
        }));
        let snap = db.clone();
        db.full_parse_observations().measure(file, h1, || ());
        assert!(snap.full_parse_observations().is_slow(file, h1));

        let rebuilt = db.rebuild_into(VlieDatabase::new());
        assert!(rebuilt.full_parse_observations().is_slow(file, h1));

        db.remove_file(&file);
        assert!(!snap.full_parse_observations().is_slow(file, h1));
    }
}
