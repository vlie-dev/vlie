// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_salsa::VlieDatabase;

/// REQ-8796: the third breach within 60 seconds warns, a fourth within
/// the minute after a warning doesn't, a breach once it passed warns
/// again, and three breaches spread over more than 60 seconds never do.
#[test]
fn three_breaches_within_sixty_seconds_warn_once_a_minute() {
    let t0 = Instant::now();
    let at = |seconds| t0 + Duration::from_secs(seconds);
    let mut guard = SnapshotGuard::default();
    let windows: Vec<(usize, bool)> = [0, 10, 20, 30, 85, 88]
        .into_iter()
        .map(|seconds| {
            let breach = guard.breach(at(seconds));
            (breach.breaches_in_window, breach.warn_user)
        })
        .collect();
    assert_eq!(
        windows,
        [
            (1, false),
            (2, false),
            (3, true),
            (4, false),
            // 30 s and 85 s are still in the window, 0 s to 20 s aren't.
            (2, false),
            (3, true),
        ]
    );

    let mut spread = SnapshotGuard::default();
    assert!(!spread.breach(at(0)).warn_user);
    assert!(!spread.breach(at(30)).warn_user);
    let expired = spread.breach(at(61));
    assert_eq!(expired.breaches_in_window, 2);
    assert!(!expired.warn_user);
}

/// Ending the workspace releases the queued snapshots before the writer
/// cancels its revision, even if all analysis threads are busy.
#[test]
fn dropping_the_guard_releases_queued_snapshots() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let claim = guard.hand_off(db.clone());
    assert_eq!(db.outstanding_snapshots(), 1);
    drop(guard);
    assert_eq!(db.outstanding_snapshots(), 0);
    assert!(claim.take().is_none());
}

/// REQ-8796: a breach drops the snapshot of a run no thread claimed, so
/// a write needn't wait for one, and leaves the claimed one to the
/// write's cancellation.
#[test]
fn a_breach_drops_only_unclaimed_snapshots() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let queued = guard.hand_off(db.clone());
    let started = guard.hand_off(db.clone());
    let running = started.take().unwrap();
    assert_eq!(db.outstanding_snapshots(), 2);

    assert_eq!(guard.breach(Instant::now()).released, 1);
    assert_eq!(db.outstanding_snapshots(), 1);
    assert!(queued.take().is_none(), "the run finds its snapshot gone");
    drop(running);
    assert_eq!(db.outstanding_snapshots(), 0);
}
