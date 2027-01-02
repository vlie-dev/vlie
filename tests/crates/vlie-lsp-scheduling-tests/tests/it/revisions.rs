// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};

/// The revision a run started on. No counter is zero, so a comparison with
/// a default instead of it shows.
const STARTED: [u64; 4] = [5, 6, 7, 8];

/// What a change moved: internal changes, reloads, storage rebuilds and
/// database writes.
type Change = [u64; 4];

const NOTHING: Change = [0, 0, 0, 0];
/// An edit writes the database.
const EDIT: Change = [0, 0, 0, 1];
/// New usage counts are an internal change that writes the database.
const INTERNAL: Change = [1, 0, 0, 1];
/// An idle reclamation replaces the storage and changes no input.
const REBUILD: Change = [0, 0, 1, 0];
const REBUILD_AND_EDIT: Change = [0, 0, 1, 1];
/// A reload is an internal change as well.
const RELOAD: Change = [1, 1, 0, 1];

const POLICIES: [(&str, Reruns); 6] = [
    ("never", Reruns::NEVER),
    ("after edits", Reruns::AFTER_EDITS),
    ("after internal", Reruns::AFTER_INTERNAL),
    ("always", Reruns::ALWAYS),
    ("to completion", Reruns::TO_COMPLETION),
    ("after membership", Reruns::AFTER_MEMBERSHIP),
];

fn version([internal, reloads, rebuilds, writes]: [u64; 4]) -> SnapshotVersion {
    SnapshotVersion::new(internal, reloads, rebuilds, writes)
}

fn after(change: Change) -> SnapshotVersion {
    let mut counts = STARTED;
    for (count, moved) in counts.iter_mut().zip(change) {
        *count += moved;
    }
    version(counts)
}

/// Assert which of [`POLICIES`] go on after `change`, in their order.
fn assert_permits(kind: StartKind, change: Change, expected: [bool; 6]) {
    for ((name, reruns), expected) in POLICIES.into_iter().zip(expected) {
        assert_eq!(
            after(change).permits(version(STARTED), reruns, kind),
            expected,
            "{name}, {kind:?}, {change:?}"
        );
    }
}

/// REQ-9816, REQ-9817, REQ-9818: what a cancelled run goes on
/// after follows from the change that cancelled it. A request reruns after
/// an edit and not after an internal change, a job the edit itself starts
/// again reruns only after an internal change, and a diagnostic pull never
/// does.
#[test]
fn a_cancelled_run_goes_on_by_the_change_that_cancelled_it() {
    use StartKind::Rerun;
    assert_permits(Rerun, EDIT, [false, true, false, true, true, true]);
    assert_permits(Rerun, INTERNAL, [false, false, true, true, true, true]);
    assert_permits(Rerun, RELOAD, [false, false, false, false, true, true]);
}

/// A storage-only rebuild preserves file IDs and does not schedule more
/// work; a real edit beside it retains its edit policy.
#[test]
fn every_run_but_a_never_rerun_one_goes_on_after_a_storage_rebuild() {
    use StartKind::Rerun;
    assert_permits(Rerun, REBUILD, [false, true, true, true, true, true]);
    assert_permits(
        Rerun,
        REBUILD_AND_EDIT,
        [false, true, false, true, true, true],
    );
}

/// A run cancelled with no change counted, as a stale file load cancels it,
/// goes on as after an edit: the file's change is still on its way.
#[test]
fn a_cancellation_no_change_explains_counts_as_an_edit() {
    assert_permits(
        StartKind::Rerun,
        NOTHING,
        [false, true, false, true, true, true],
    );
}

/// A run that waited for its first snapshot has none an edit could cancel,
/// so even a diagnostic pull starts on the edited text. Only a job the edit
/// schedules again is dropped.
#[test]
fn a_deferred_first_run_starts_after_edits_and_rebuilds() {
    use StartKind::Initial;
    assert_permits(Initial, NOTHING, [true; 6]);
    assert_permits(Initial, REBUILD, [true; 6]);
    assert_permits(Initial, EDIT, [true, true, false, true, true, true]);
    assert_permits(
        Initial,
        REBUILD_AND_EDIT,
        [true, true, false, true, true, true],
    );
}

/// REQ-9817: an internal change or a reload makes the work a waiting run
/// prepared obsolete, so it follows the policy of a running one.
#[test]
fn a_deferred_first_run_follows_its_policy_after_an_internal_change() {
    use StartKind::Initial;
    assert_permits(Initial, INTERNAL, [false, false, true, true, true, true]);
    assert_permits(Initial, RELOAD, [false, false, false, false, true, true]);
}

/// A reload renumbers the files, which an internal change that came with it
/// doesn't excuse. An internal change decides before the edits beside it.
#[test]
fn the_change_that_invalidates_most_decides() {
    use StartKind::Rerun;
    for change in [[3, 1, 0, 9], [0, 1, 0, 0], [0, 1, 1, 0]] {
        assert_permits(Rerun, change, [false, false, false, false, true, true]);
    }
    for change in [[1, 0, 0, 0], [1, 0, 1, 1], [4, 0, 0, 9]] {
        assert_permits(Rerun, change, [false, false, true, true, true, true]);
    }
}

/// REQ-9897: input handles survive every write but a reload and a storage
/// rebuild, and what a run read holds only while nothing at all changed.
#[test]
fn handles_outlive_edits_and_read_values_outlive_nothing() {
    for (change, same_storage, same_inputs) in [
        (NOTHING, true, true),
        (EDIT, true, false),
        (INTERNAL, true, false),
        ([1, 0, 0, 0], true, false),
        (REBUILD, false, false),
        (RELOAD, false, false),
    ] {
        let (now, started) = (after(change), version(STARTED));
        assert_eq!(now.same_storage(started), same_storage, "{change:?}");
        assert_eq!(now.has_inputs_of(started), same_inputs, "{change:?}");
        assert_eq!(started.same_storage(now), same_storage, "{change:?}");
    }
}

/// REQ-9865: only a run that goes on after a reload waits for the
/// index the reload builds, and only a shutdown flush waits for membership
/// discovery too.
#[test]
fn only_runs_that_outlive_a_reload_wait_for_its_scans() {
    let waits = POLICIES.map(|(name, reruns)| {
        (
            name,
            reruns.waits_for_index(),
            reruns.waits_for_membership(),
        )
    });
    assert_eq!(
        waits,
        [
            ("never", false, false),
            ("after edits", false, false),
            ("after internal", false, false),
            ("always", false, false),
            ("to completion", true, false),
            ("after membership", true, true),
        ]
    );
}

#[test]
fn exhaustive_permits_matrix_covers_all_sixteen_counter_deltas_both_start_kinds_and_all_policies() {
    let base = SnapshotVersion::new(10, 20, 30, 40);

    for d_internal in [false, true] {
        for d_reload in [false, true] {
            for d_rebuild in [false, true] {
                for d_db in [false, true] {
                    let delta = [
                        u64::from(d_internal),
                        u64::from(d_reload),
                        u64::from(d_rebuild),
                        u64::from(d_db),
                    ];
                    let current = SnapshotVersion::new(
                        10 + delta[0],
                        20 + delta[1],
                        30 + delta[2],
                        40 + delta[3],
                    );

                    assert_eq!(
                        current.same_storage(base),
                        !d_reload && !d_rebuild,
                        "same_storage for {delta:?}"
                    );
                    assert_eq!(
                        base.same_storage(current),
                        !d_reload && !d_rebuild,
                        "symmetric same_storage for {delta:?}"
                    );
                    let unchanged = !d_internal && !d_reload && !d_rebuild && !d_db;
                    assert_eq!(
                        current.has_inputs_of(base),
                        unchanged,
                        "has_inputs_of for {delta:?}"
                    );
                    assert_eq!(
                        base.has_inputs_of(current),
                        unchanged,
                        "symmetric has_inputs_of for {delta:?}"
                    );

                    for kind in [StartKind::Initial, StartKind::Rerun] {
                        let expected: [bool; 6] = if d_reload {
                            [false, false, false, false, true, true]
                        } else if d_internal {
                            [false, false, true, true, true, true]
                        } else if kind == StartKind::Initial {
                            if d_db {
                                [true, true, false, true, true, true]
                            } else {
                                [true, true, true, true, true, true]
                            }
                        } else if !d_db && d_rebuild {
                            [false, true, true, true, true, true]
                        } else {
                            [false, true, false, true, true, true]
                        };

                        for ((name, policy), want) in POLICIES.into_iter().zip(expected) {
                            assert_eq!(
                                current.permits(base, policy, kind),
                                want,
                                "policy={name} kind={kind:?} delta={delta:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn snapshot_version_default_extremes_and_reruns_traits_behave_consistently() {
    let zero = SnapshotVersion::default();
    assert_eq!(zero, SnapshotVersion::new(0, 0, 0, 0));
    assert!(zero.same_storage(zero));
    assert!(zero.has_inputs_of(zero));
    assert!(format!("{zero:?}").contains("SnapshotVersion"));

    let max = SnapshotVersion::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    assert!(max.same_storage(max));
    assert!(max.has_inputs_of(max));
    assert!(!max.same_storage(zero));
    assert!(!max.has_inputs_of(zero));

    // Only `db_mutations` differing at `u64::MAX` keeps storage identity intact.
    let max_prev_write = SnapshotVersion::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX - 1);
    assert!(max.same_storage(max_prev_write));
    assert!(!max.has_inputs_of(max_prev_write));
    assert!(max.permits(max_prev_write, Reruns::AFTER_EDITS, StartKind::Rerun));
    assert!(!max.permits(max_prev_write, Reruns::AFTER_INTERNAL, StartKind::Rerun));

    // Pairwise distinctness of all 6 `Reruns` constants and `StartKind` variants.
    assert_ne!(StartKind::Initial, StartKind::Rerun);
    for (i, (left_name, left)) in POLICIES.iter().enumerate() {
        assert_eq!(*left, *left, "{left_name}");
        assert!(!format!("{left:?}").is_empty());
        for (right_name, right) in &POLICIES[i + 1..] {
            assert_ne!(left, right, "{left_name} vs {right_name}");
        }
    }
}
