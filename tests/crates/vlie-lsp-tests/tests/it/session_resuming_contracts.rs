// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::FileId;

use vlie_lsp_execution::grant;
use vlie_lsp_execution::{Lease, Snapshots};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS;
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_tests::scheduling::{holding, write_within};
use vlie_salsa::VlieDatabase;

/// The text of `file` on `db`.
fn text(db: &VlieDatabase, file: FileId) -> String {
    db.lookup_file(file)
        .map(|source| source.content(db).to_string())
        .unwrap_or_default()
}

/// `state` with `file` holding `class A {}`, then `class B {}` after an
/// edit, an internal change first when `internal`, and the version
/// before the edit.
fn edited(internal: bool) -> (ServerState, FileId, SnapshotVersion) {
    let file = FileId::new(0);
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let started = state.snapshot_version();
    if internal {
        state.internal_change();
    }
    state.before_db_mutation(Update::Document);
    let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
    state.workspace.db = write_within(db, file, "class B {}");
    (state, file, started)
}

/// REQ-9887: a run an edit cancelled, which goes on after edits, gets a
/// snapshot of the edited text through the guard, and its latest
/// revision moves to the one it got.
#[test]
fn a_granted_round_takes_the_edited_revision_through_the_guard() {
    let (mut state, file, started) = edited(false);
    let (claim, granted) = grant(state.snapshot_access(), started, Reruns::ALWAYS, None)
        .expect("the round was refused");
    assert_eq!(granted, state.snapshot_version());
    assert_ne!(granted, started);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
    let snapshot = claim.take().expect("nothing shed the snapshot");
    assert_eq!(text(&snapshot, file), "class B {}");
}

/// A run whose rules don't go on after the change that cancelled it
/// takes no snapshot: a publish after an edit, which publishes again
/// itself, and any run after a reload, which renumbered its files.
#[test]
fn a_refused_round_takes_no_snapshot() {
    let (mut state, _, started) = edited(false);
    assert!(
        grant(
            state.snapshot_access(),
            started,
            Reruns::AFTER_INTERNAL,
            None
        )
        .is_none()
    );
    assert!(grant(state.snapshot_access(), started, Reruns::NEVER, None).is_none());
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

    let (mut state, _, started) = edited(true);
    assert!(
        grant(
            state.snapshot_access(),
            started,
            Reruns::AFTER_INTERNAL,
            None
        )
        .is_some()
    );
    let (mut state, _, started) = edited(true);
    assert!(grant(state.snapshot_access(), started, Reruns::AFTER_EDITS, None).is_none());

    let (mut state, _, started) = edited(false);
    state.workspace.rebuilds.reloaded();
    assert!(
        grant(
            state.snapshot_access(),
            started,
            Reruns::TO_COMPLETION,
            None
        )
        .is_none()
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// Dropping a snapshot for I/O or another diagnostic round must not
/// allow its handles to be read from a replacement storage.
#[test]
fn a_storage_rebuild_refuses_in_run_reads_but_allows_fresh_work() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let file = FileId::new(0);
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let started = state.snapshot_version();
    let snapshot = state.snapshot();
    assert_eq!(text(&snapshot, file), "class A {}");
    drop(snapshot);
    vlie_lsp_session::idle::rebuild(&mut state);
    let current = state.snapshot_version();
    assert!(
        !current.has_inputs_of(started),
        "read_again must refuse the old storage"
    );
    assert!(
        grant(
            state.snapshot_access(),
            started,
            Reruns::TO_COMPLETION,
            None
        )
        .is_none()
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    assert!(current.permits(started, Reruns::AFTER_INTERNAL, StartKind::Rerun));
    assert!(current.permits(started, Reruns::TO_COMPLETION, StartKind::Rerun));
    assert_eq!(text(&state.workspace.db, file), "class A {}");
}

/// REQ-1355: a round a newer request superseded takes no snapshot, and
/// superseding the run drops a snapshot handed to it but not yet taken.
#[test]
fn a_superseded_round_takes_no_snapshot() {
    let tracker = vlie_lsp_scheduling::superseding::Superseding::default();
    let uri = gen_lsp_types::Uri::from("file:///w/A.java");
    let first = tracker.begin(&uri);
    let (mut state, _, started) = edited(false);
    let (claim, _) = grant(
        state.snapshot_access(),
        started,
        Reruns::ALWAYS,
        Some(&first.cancel),
    )
    .expect("the round was refused");
    let _newer = tracker.begin(&uri);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    assert!(claim.take().is_none());
    assert!(
        grant(
            state.snapshot_access(),
            started,
            Reruns::ALWAYS,
            Some(&first.cancel)
        )
        .is_none()
    );
}

/// REQ-8796: a round's snapshot waits in a claim the guard sheds when a
/// write finds more than 16 live snapshots, so the write never waits on
/// a run that hasn't taken it yet.
#[test]
fn the_guard_sheds_a_round_no_thread_took() {
    let (mut state, file, started) = edited(false);
    let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let (claim, _) = grant(state.snapshot_access(), started, Reruns::ALWAYS, None)
        .expect("the round was refused");
    assert_eq!(state.workspace.db.outstanding_snapshots(), 17);
    state.before_db_mutation(Update::Document);
    drop(held);
    let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
    state.workspace.db = write_within(db, file, "class C {}");
    assert!(claim.take().is_none());
}

/// A run that never asked for another snapshot tells a write's
/// cancellation from a panic on the snapshot it started on, and a run
/// with no way to ask ends its snapshots after the first.
#[test]
fn the_first_snapshot_answers_for_the_run_until_it_is_taken() {
    let file = FileId::new(0);
    let db = holding(VlieDatabase::new(), file, "class A {}");
    let lease = Lease::default();
    let mut snapshots = Snapshots::new(db, &lease);
    assert!(!snapshots.revision_moved());
    let first = snapshots.next_snapshot().expect("the first snapshot");
    assert_eq!(text(&first, file), "class A {}");
    drop(first);
    assert!(snapshots.next_snapshot().is_none());
    assert!(!snapshots.revision_moved());
}
