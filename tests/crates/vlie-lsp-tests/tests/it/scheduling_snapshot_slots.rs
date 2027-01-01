// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_scheduling::snapshots::{MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard};
use vlie_salsa::VlieDatabase;

/// Handing off a burst of live snapshots scans at most a geometric
/// series of slots, and a later purge discards dropped claims.
#[test]
fn handoff_purges_only_when_the_slots_double() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let mut live = Vec::new();
    let mut purges = 0;
    for _ in 0..256 {
        let before = guard.slot_load().2;
        live.push(guard.hand_off(db.clone()));
        if before != guard.slot_load().2 {
            purges += 1;
        }
    }
    assert_eq!(purges, 5);
    drop(live);
    let queued = guard.hand_off(db.clone());
    assert_eq!(guard.slot_load().0, 1);
    assert!(guard.slot_load().1 <= 64);
    assert_eq!(guard.slot_load().2, MAX_OUTSTANDING_SNAPSHOTS);
    assert_eq!(db.outstanding_snapshots(), 1);
    drop(queued);
    assert_eq!(db.outstanding_snapshots(), 0);
}

#[test]
fn handoff_reuses_the_small_slot_allocation_after_purging() {
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    for _ in 0..MAX_OUTSTANDING_SNAPSHOTS {
        drop(guard.hand_off(db.clone()));
    }
    let capacity = guard.slot_load().1;
    assert!(capacity >= MAX_OUTSTANDING_SNAPSHOTS);
    for cycle in 0..4 {
        drop(guard.hand_off(db.clone()));
        assert_eq!(guard.slot_load().0, 1, "purge {cycle}");
        assert_eq!(guard.slot_load().1, capacity, "purge {cycle}");
        for _ in 1..MAX_OUTSTANDING_SNAPSHOTS {
            drop(guard.hand_off(db.clone()));
        }
    }
}
