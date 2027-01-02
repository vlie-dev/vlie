// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use vlie_core::FileId;
use vlie_lsp_scheduling::snapshots::{Breach, Claim, MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard};
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::scheduling::{holding, text_of, write_within};

const FILE: FileId = FileId::new(0);

/// How many breaches the window holds after each of those `seconds` after
/// the first, and whether that one warns.
fn breaches(seconds: &[u64]) -> Vec<(usize, bool)> {
    let first = Instant::now();
    let mut guard = SnapshotGuard::default();
    seconds
        .iter()
        .map(|&seconds| {
            let breach = guard.breach(first + Duration::from_secs(seconds));
            (breach.breaches_in_window, breach.warn_user)
        })
        .collect()
}

/// REQ-8796: the third breach within 60 seconds warns, a fourth within
/// the minute after a warning doesn't, and a breach once it passed warns
/// again.
#[test]
fn three_breaches_within_sixty_seconds_warn_once_a_minute() {
    assert_eq!(
        breaches(&[0, 10, 20, 30, 85, 88]),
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
}

/// REQ-8796: three breaches are within 60 seconds when the last comes 60
/// seconds after the first, and not a second later.
#[test]
fn a_breach_leaves_the_window_after_sixty_seconds() {
    for (last, expected) in [(59, (3, true)), (60, (3, true)), (61, (2, false))] {
        let found = breaches(&[0, 30, last]);
        assert_eq!(found[2], expected, "the last one at {last} s");
    }
}

/// REQ-8796: while breaches go on, the user is warned once every 60
/// seconds and not once a breach.
#[test]
fn a_lasting_breach_warns_again_a_minute_after_the_warning() {
    for (last, warns) in [(79, false), (80, true)] {
        let found = breaches(&[0, 10, 20, 40, 60, last]);
        assert!(found[2].1, "the third one warns");
        assert!(!found[3].1 && !found[4].1, "within the minute");
        assert_eq!(found[5].1, warns, "the last one at {last} s");
    }
}

/// A run takes the snapshot of the revision it was handed.
#[test]
fn a_claim_gives_the_snapshot_it_was_handed() {
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let mut guard = SnapshotGuard::default();
    let claim = guard.hand_off(db.clone());
    let snapshot = claim.take().expect("nothing released the snapshot");
    assert_eq!(text_of(&snapshot, FILE), "class A {}");
    assert_eq!(db.outstanding_snapshots(), 1);
}

/// The run owns its snapshot, so one the runtime drops unrun holds up no
/// write.
#[test]
fn a_run_dropped_unrun_drops_its_snapshot() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let claim = guard.hand_off(db.clone());
    assert_eq!(db.outstanding_snapshots(), 1);
    drop(claim);
    assert_eq!(db.outstanding_snapshots(), 0);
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

/// REQ-8796: with every queued snapshot released, a write lands while the
/// runs that wanted them still wait for a thread.
#[test]
fn a_write_lands_once_a_breach_released_the_queue() {
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let mut guard = SnapshotGuard::default();
    let queued: Vec<Claim> = (0..=MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| guard.hand_off(db.clone()))
        .collect();
    assert_eq!(guard.breach(Instant::now()).released, 17);
    let db = write_within(db, FILE, "class B {}");
    assert_eq!(text_of(&db, FILE), "class B {}");
    assert!(queued.into_iter().all(|claim| claim.take().is_none()));
}

/// REQ-8796: a breach finds every queued snapshot of a long burst, however
/// many runs before it were claimed or dropped.
#[test]
fn a_breach_releases_every_queued_snapshot_of_a_burst() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let mut queued = Vec::new();
    let mut running = Vec::new();
    for run in 0..90 {
        let claim = guard.hand_off(db.clone());
        match run % 3 {
            0 => queued.push(claim),
            1 => running.extend(claim.take()),
            _ => drop(claim),
        }
    }
    assert_eq!(db.outstanding_snapshots(), 60);
    assert_eq!(guard.breach(Instant::now()).released, 30);
    assert_eq!(db.outstanding_snapshots(), 30);
    assert!(queued.into_iter().all(|claim| claim.take().is_none()));
    drop(running);
}

/// A breach releases a snapshot once, so the next one counts only what was
/// handed over after it.
#[test]
fn each_breach_counts_only_what_it_released() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let now = Instant::now();
    let quiet = Breach {
        released: 0,
        breaches_in_window: 1,
        warn_user: false,
    };
    assert_eq!(guard.breach(now), quiet, "nothing was queued");
    let first = [0, 1].map(|_| guard.hand_off(db.clone()));
    assert_eq!(guard.breach(now).released, 2);
    let second = guard.hand_off(db);
    assert_eq!(guard.breach(now).released, 1);
    drop((first, second));
}

#[test]
fn max_outstanding_snapshots_boundary_tracks_taken_versus_breach_released_claims() {
    assert_eq!(MAX_OUTSTANDING_SNAPSHOTS, 16);
    let db = holding(VlieDatabase::new(), FILE, "class Boundary {}");
    let mut guard = SnapshotGuard::default();

    let mut taken_snapshots = Vec::new();
    let mut queued_claims = Vec::new();
    for index in 0..MAX_OUTSTANDING_SNAPSHOTS {
        let claim = guard.hand_off(db.clone());
        if index < MAX_OUTSTANDING_SNAPSHOTS / 2 {
            taken_snapshots.push(claim.take().expect("taken before breach"));
        } else {
            queued_claims.push(claim);
        }
    }
    assert_eq!(db.outstanding_snapshots(), MAX_OUTSTANDING_SNAPSHOTS);

    let extra = guard.hand_off(db.clone());
    assert_eq!(db.outstanding_snapshots(), MAX_OUTSTANDING_SNAPSHOTS + 1);

    let outcome = guard.breach(Instant::now());
    assert_eq!(
        outcome,
        Breach {
            released: (MAX_OUTSTANDING_SNAPSHOTS / 2) + 1,
            breaches_in_window: 1,
            warn_user: false,
        }
    );
    assert_eq!(db.outstanding_snapshots(), MAX_OUTSTANDING_SNAPSHOTS / 2);
    assert!(extra.take().is_none());
    for claim in queued_claims {
        assert!(claim.take().is_none());
    }
    for snap in &taken_snapshots {
        assert_eq!(text_of(snap, FILE), "class Boundary {}");
    }
    drop(taken_snapshots);
    assert_eq!(db.outstanding_snapshots(), 0);
}

#[test]
fn breach_window_and_warning_cooldown_honor_exact_nanosecond_sixty_second_boundaries() {
    let origin = Instant::now();
    let sixty_secs = Duration::from_secs(60);
    let one_ns = Duration::from_nanos(1);

    // Window expiry uses strict `>`: +60s is still inside the window, +60s+1ns is outside.
    let mut exact_window = SnapshotGuard::default();
    assert!(!exact_window.breach(origin).warn_user);
    assert!(
        !exact_window
            .breach(origin + Duration::from_secs(20))
            .warn_user
    );
    let at_sixty = exact_window.breach(origin + sixty_secs);
    assert_eq!(at_sixty.breaches_in_window, 3);
    assert!(at_sixty.warn_user);

    let mut past_window = SnapshotGuard::default();
    assert!(!past_window.breach(origin).warn_user);
    assert!(
        !past_window
            .breach(origin + Duration::from_secs(20))
            .warn_user
    );
    let past_sixty = past_window.breach(origin + sixty_secs + one_ns);
    assert_eq!(past_sixty.breaches_in_window, 2);
    assert!(!past_sixty.warn_user);

    // Cooldown uses `>=`: 60s minus 1ns after a warning stays silent, exact +60s warns again.
    let warn_at = origin + Duration::from_secs(10);
    let mut cooldown = SnapshotGuard::default();
    cooldown.breach(origin);
    cooldown.breach(origin + Duration::from_secs(5));
    let first_warn = cooldown.breach(warn_at);
    assert!(first_warn.warn_user);
    assert!(!cooldown.breach(warn_at + Duration::from_secs(30)).warn_user);

    let before_cooldown_end = cooldown.breach(warn_at + sixty_secs - one_ns);
    assert_eq!(before_cooldown_end.breaches_in_window, 3);
    assert!(!before_cooldown_end.warn_user);

    let at_cooldown_end = cooldown.breach(warn_at + sixty_secs);
    assert_eq!(at_cooldown_end.breaches_in_window, 4);
    assert!(at_cooldown_end.warn_user);
}

#[test]
fn dropping_snapshot_guard_releases_unclaimed_burst_while_preserving_taken_snapshots() {
    let db = holding(VlieDatabase::new(), FILE, "class Alive {}");
    let mut guard = SnapshotGuard::default();

    let mut queued = Vec::new();
    let mut active = Vec::new();
    for i in 0..(MAX_OUTSTANDING_SNAPSHOTS * 2) {
        let claim = guard.hand_off(db.clone());
        match i % 3 {
            0 => queued.push(claim),
            1 => active.push(claim.take().expect("worker took snapshot")),
            _ => drop(claim),
        }
    }
    let active_count = active.len();
    assert_eq!(db.outstanding_snapshots(), active_count + queued.len());

    drop(guard);
    assert_eq!(db.outstanding_snapshots(), active_count);
    for claim in queued {
        assert!(claim.take().is_none());
    }
    for snap in &active {
        assert_eq!(text_of(snap, FILE), "class Alive {}");
    }
    drop(active);
    assert_eq!(db.outstanding_snapshots(), 0);
}
