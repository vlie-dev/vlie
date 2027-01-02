// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use vlie_core::{ContentHash, FileId};
use vlie_salsa::{Db as _, FullParseObservations, VlieDatabase};

#[test]
fn parse_observations_records_slow_parses_and_survives_fast_reparse() {
    static ELAPSED: AtomicU64 = AtomicU64::new(6_000);
    let slow_obs = FullParseObservations::with_elapsed(|_| {
        Duration::from_millis(ELAPSED.load(Ordering::Relaxed))
    });
    let file = FileId::new(1);
    let h1 = ContentHash::of("class Slow {}");
    let h2 = ContentHash::of("class Other {}");

    let value = slow_obs.measure(file, h1, || 42);
    assert_eq!(value, 42);
    assert!(slow_obs.is_slow(file, h1));
    assert!(!slow_obs.is_slow(file, h2));

    // A fast reparse of the same content must not clear the observation.
    ELAPSED.store(1_000, Ordering::Relaxed);
    slow_obs.measure(file, h1, || ());
    assert!(slow_obs.is_slow(file, h1));

    // A parse of exactly the threshold isn't slow, and one past it is.
    let at_threshold = FileId::new(2);
    for (elapsed, slow) in [(5_000, false), (5_001, true)] {
        ELAPSED.store(elapsed, Ordering::Relaxed);
        slow_obs.measure(at_threshold, h1, || ());
        assert_eq!(slow_obs.is_slow(at_threshold, h1), slow, "{elapsed} ms");
    }

    // Removing the file clears its observation.
    slow_obs.remove(file);
    assert!(!slow_obs.is_slow(file, h1));
    assert!(slow_obs.is_slow(at_threshold, h1), "another file's stays");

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
