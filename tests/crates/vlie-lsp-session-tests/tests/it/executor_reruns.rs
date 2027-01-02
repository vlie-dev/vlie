// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use async_lsp::ErrorCode;
use parking_lot::Mutex;
use salsa::Database;
use tokio::sync::{Semaphore, oneshot};
use vlie_core::FileId;
use vlie_lsp_execution::deferred::IndexState;
use vlie_lsp_execution::{Lease, start_on};
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::retry::Rerun;
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS;
use vlie_lsp_session::executor::{
    SnapshotRoute, SnapshotWanted, deliver_snapshot, indexed, indexing_failed, rerun_on_state,
    reused, runs, wanted_run,
};
use vlie_lsp_session::guard::Update;
use vlie_lsp_session::server::ServerState;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::scheduling::{holding, occupied, write_within};

use crate::disk_sync_membership::reconcile_now;
use crate::support::state::closed_state;

/// A state whose workspace a gate can take a turn on.
fn gateable() -> ServerState {
    use std::collections::{BTreeMap, BTreeSet};

    let mut state = closed_state();
    let config = vlie_salsa::DiagnosticsConfig::new(
        &state.workspace.db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    state.workspace.db.set_diagnostics_config(config);
    state
}

/// Gives a gate a private draft without changing any workspace snapshot.
fn gate(state: &mut ServerState) {
    state
        .gate_turn(state.workspace.db_mutations, |workspace| {
            vlie_salsa::AnalysisDraft::from_workspace(workspace.db)
                .database_mut()
                .gc_sweep();
        })
        .unwrap();
}

/// Gate analysis does not cancel requests even when their rerun policy
/// disallows another execution.
#[tokio::test(flavor = "multi_thread")]
async fn a_gate_does_not_cancel_requests_regardless_of_rerun_policy() {
    for reruns in [Reruns::NEVER, Reruns::AFTER_EDITS] {
        let mut state = gateable();
        let (started, wait_started) = mpsc::channel();
        let release = Arc::new(std::sync::Barrier::new(2));
        let ready = Arc::clone(&release);
        let work = reused(move |db: &VlieDatabase| {
            started.send(()).unwrap();
            ready.wait();
            db.unwind_if_revision_cancelled();
        });
        let run = runs::<(), _, _>(&mut state, work, reruns, None, None);
        wait_started.recv().unwrap();
        gate(&mut state);
        release.wait();
        assert!(run.await.is_ok(), "{reruns:?}");
    }
}

/// A request refused while it waited for a permit never ran, so a gate that
/// took its turn meanwhile isn't what cancelled it.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_refused_before_its_first_run_names_no_gate() {
    let mut state = gateable();
    let pool = Arc::new(Semaphore::new(0));
    let work = reused(|_: &VlieDatabase| panic!("the request ran"));
    let run = runs::<(), _, _>(&mut state, work, Reruns::NEVER, Some(pool.clone()), None);
    gate(&mut state);
    state.internal_change();
    pool.add_permits(1);
    assert!(matches!(run.await, Err(Run::Cancelled)));
}

/// REQ-1299: a request the client cancelled while its rerun waited for
/// the main loop takes no snapshot and prepares no work at its turn.
#[test]
fn a_cancelled_request_takes_no_snapshot_at_its_turn() {
    let mut state = closed_state();
    let prepared = Arc::new(AtomicUsize::new(0));
    let counted = prepared.clone();
    let prepare = move |_: &ServerState| {
        counted.fetch_add(1, Ordering::SeqCst);
        |_: &VlieDatabase| ()
    };
    let (sender, receiver) = oneshot::channel::<Rerun<()>>();
    drop(receiver);
    let started = state.snapshot_version();
    let wanted = wanted_run(
        sender,
        started,
        Reruns::AFTER_EDITS,
        StartKind::Rerun,
        Arc::new(prepare),
        Lease::default(),
    );
    deliver_snapshot(&mut state, wanted);
    assert_eq!(prepared.load(Ordering::SeqCst), 0);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// Canceling an index wait releases its captured preparation immediately,
/// even while the scan is still running.
#[test]
fn a_cancelled_parked_run_releases_its_captures() {
    let mut state = closed_state();
    state.workspace.rebuilds.reloaded();
    let captured = Arc::new(());
    let owned = captured.clone();
    let wanted = SnapshotWanted::new(true, false, move |_| drop(owned));
    let pending = wanted.pending();
    deliver_snapshot(&mut state, wanted);
    assert_eq!(Arc::strong_count(&captured), 2);
    drop(pending);
    assert_eq!(Arc::strong_count(&captured), 1);
    let parked = state.workspace.rebuilds.take_waiting();
    assert_eq!(parked.len(), 1);
    assert!(!parked[0].wanted.is_pending());
}

/// A peer that completes indexing must not prepare another connection's
/// work with the peer's settings and position encoding.
#[test]
fn a_parked_run_never_executes_on_the_indexing_peer() {
    let mut origin = closed_state();
    let mut peer = closed_state();
    origin.workspace.rebuilds.reloaded();
    let prepared = Arc::new(AtomicUsize::new(0));
    let counted = prepared.clone();
    let prepare = move |_: &ServerState| {
        counted.fetch_add(1, Ordering::SeqCst);
        |_: &VlieDatabase| ()
    };
    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        origin.snapshot_version(),
        Reruns::TO_COMPLETION,
        StartKind::Initial,
        Arc::new(prepare),
        Lease::default(),
    );
    deliver_snapshot(&mut origin, wanted);
    std::mem::swap(&mut origin.workspace, &mut peer.workspace);
    indexed(&mut peer);
    assert_eq!(prepared.load(Ordering::SeqCst), 0);
    // The test origin's connection is closed, so its work is discarded.
    assert!(receiver.blocking_recv().is_err());
}

/// Revision counts are local to a workspace actor. Two actors at the same
/// counts cannot accept each other's deferred snapshot asks.
#[test]
fn a_deferred_run_is_refused_after_a_workspace_change() {
    let original = closed_state();
    let mut replacement = closed_state();
    assert_eq!(original.snapshot_version(), replacement.snapshot_version());
    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        original.snapshot_version(),
        Reruns::AFTER_EDITS,
        StartKind::Initial,
        Arc::new(|_: &ServerState| |_: &VlieDatabase| ()),
        Lease::default(),
    );
    let route = SnapshotRoute::new(&original);
    let wanted = route.bind(wanted);
    deliver_snapshot(&mut replacement, wanted);
    assert!(receiver.blocking_recv().is_err());
    assert_eq!(replacement.workspace.db.outstanding_snapshots(), 0);
}

/// The same preparation panic is a request failure even when the work
/// arrived as a deferred event instead of synchronous dispatch.
#[tokio::test]
async fn deferred_preparation_panics_report_a_request_failure() {
    let mut state = closed_state();
    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        state.snapshot_version(),
        Reruns::AFTER_EDITS,
        StartKind::Initial,
        Arc::new(|_: &ServerState| -> fn(&VlieDatabase) { panic!("broken preparation") }),
        Lease::default(),
    );
    deliver_snapshot(&mut state, wanted);
    let Ok(Rerun::Started { run, .. }) = receiver.await else {
        panic!("the preparation failure did not reach the request");
    };
    assert!(matches!(run.await, Run::Panicked(message) if message.contains("broken preparation")));
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// REQ-9865: a run to completion that asks while the workspace is
/// indexed waits with no snapshot, and prepares its work from the
/// server state once the indexing ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_to_completion_waits_for_the_index_and_prepares_then() {
    let mut state = closed_state();
    state.workspace.rebuilds.reloaded();
    let prepared = Arc::new(Mutex::new(Vec::new()));
    let seen = prepared.clone();
    let prepare = move |state: &ServerState| {
        seen.lock().push(state.workspace.rebuilds.is_building());
        |_: &VlieDatabase| 7
    };
    let (sender, receiver) = oneshot::channel();
    let started = SnapshotVersion::default();
    let wanted = wanted_run(
        sender,
        started,
        Reruns::TO_COMPLETION,
        StartKind::Initial,
        Arc::new(prepare),
        Lease::default(),
    );
    deliver_snapshot(&mut state, wanted);
    assert!(prepared.lock().is_empty(), "it waits for the index");
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

    indexed(&mut state);
    assert_eq!(*prepared.lock(), [false]);
    let Ok(Rerun::Started { run, .. }) = receiver.await else {
        panic!("the run was refused after the index was built");
    };
    assert!(matches!(run.await, Run::Done(7)));
}

/// REQ-1300, REQ-9865: a run whose turn comes with a background permit
/// while the index is built gives the permit back, unstarted, so
/// indexing and other background work never wait on a run that itself
/// waits for the index.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_gives_its_permit_back_while_the_index_is_built() {
    let mut state = closed_state();
    state.workspace.rebuilds.reloaded();
    let pool = Arc::new(Semaphore::new(1));
    let permit = Some(Arc::new(pool.clone().try_acquire_owned().unwrap()));
    let (sender, receiver) = oneshot::channel::<Rerun<u8>>();
    let prepare = Arc::new(|_: &ServerState| |_: &VlieDatabase| 7);
    let lease = Lease::new(None, permit);
    let started = SnapshotVersion::default();
    let wanted = wanted_run(
        sender,
        started,
        Reruns::TO_COMPLETION,
        StartKind::Initial,
        prepare,
        lease,
    );
    assert!(
        !wanted.waits(&IndexState::Building, true),
        "a run holding a permit never parks"
    );
    deliver_snapshot(&mut state, wanted);
    assert!(matches!(receiver.await, Ok(Rerun::Unindexed)));
    assert_eq!(pool.available_permits(), 1, "the permit is back");
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// REQ-8796, REQ-9830: a publish still queued when the usage counts'
/// write finds more than 16 snapshots loses its snapshot, and runs again
/// on the counts' revision once the write is in, with no other edit.
#[tokio::test(flavor = "multi_thread")]
async fn a_publish_the_guard_sheds_runs_again_after_the_write() {
    let (runtime, release) = occupied();
    let file = FileId::new(0);
    let mut state = closed_state();
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let prepare =
        reused(move |db: &VlieDatabase| db.lookup_file(file).unwrap().content(db).to_string());
    let started = state.snapshot_version();
    let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let work = prepare(&state);
    let snapshot = state.snapshot();
    let queued = start_on(
        &runtime,
        snapshot,
        work,
        &mut state.workspace.snapshots,
        Lease::default(),
    );

    // The usage counts land: an internal change, written past the limit.
    state.internal_change();
    state.before_db_mutation(Update::UsageCounts);
    drop(held);
    let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
    state.workspace.db = write_within(db, file, "class B {}");
    let _ = release.send(());
    assert!(matches!(queued.await, Run::Cancelled));

    let Rerun::Started { run, .. } = rerun_on_state(
        &mut state,
        started,
        Reruns::AFTER_INTERNAL,
        StartKind::Rerun,
        &prepare,
        Lease::default(),
    ) else {
        panic!("the shed publish was refused");
    };
    assert!(matches!(run.await, Run::Done(ref text) if text == "class B {}"));
    drop(runtime);
}

/// Deferred `StartKind::Initial` (waiting for a background permit before ever
/// claiming a snapshot) and `StartKind::Rerun` (retrying after a cancelled
/// snapshot) apply distinct admission rules across document edits, internal
/// changes, storage-only rebuilds, and full workspace reloads.
#[tokio::test(flavor = "multi_thread")]
async fn deferred_initial_versus_rerun_across_edit_internal_rebuild_and_reload() {
    let policies = [
        ("NEVER", Reruns::NEVER),
        ("AFTER_EDITS", Reruns::AFTER_EDITS),
        ("AFTER_INTERNAL", Reruns::AFTER_INTERNAL),
        ("ALWAYS", Reruns::ALWAYS),
        ("TO_COMPLETION", Reruns::TO_COMPLETION),
    ];
    let prepare = reused(|_: &VlieDatabase| 11u8);

    async fn started(outcome: Rerun<u8>) -> bool {
        match outcome {
            Rerun::Started { run, .. } => matches!(run.await, Run::Done(11)),
            Rerun::Refused => false,
            Rerun::Unindexed | Rerun::Failed(_) => panic!("unexpected index state"),
        }
    }

    // 1. Document edit (`db_mutations` moves alone):
    //    - Initial permits NEVER (first snapshot of a queued pull) and edit-capable
    //      policies, but refuses AFTER_INTERNAL (edit schedules its own replacement job).
    //    - Rerun refuses NEVER and AFTER_INTERNAL, permits AFTER_EDITS / ALWAYS / TO_COMPLETION.
    let mut edit_state = closed_state();
    let base = edit_state.snapshot_version();
    edit_state.before_db_mutation(Update::DocumentEdit);
    for ((name, policy), (allow_init, allow_rerun)) in policies.into_iter().zip([
        (true, false),
        (true, true),
        (false, false),
        (true, true),
        (true, true),
    ]) {
        let init = rerun_on_state(
            &mut edit_state,
            base,
            policy,
            StartKind::Initial,
            &prepare,
            Lease::default(),
        );
        assert_eq!(started(init).await, allow_init, "edit initial {name}");
        let rerun = rerun_on_state(
            &mut edit_state,
            base,
            policy,
            StartKind::Rerun,
            &prepare,
            Lease::default(),
        );
        assert_eq!(started(rerun).await, allow_rerun, "edit rerun {name}");
    }

    // 2. Internal change (`internal_changes` moves):
    //    Both Initial and Rerun refuse NEVER and AFTER_EDITS, and permit
    //    AFTER_INTERNAL, ALWAYS, and TO_COMPLETION.
    let mut internal_state = closed_state();
    let base = internal_state.snapshot_version();
    internal_state.internal_change();
    internal_state.before_db_mutation(Update::Configuration);
    for ((name, policy), expected) in policies.into_iter().zip([false, false, true, true, true]) {
        for kind in [StartKind::Initial, StartKind::Rerun] {
            let out = rerun_on_state(
                &mut internal_state,
                base,
                policy,
                kind,
                &prepare,
                Lease::default(),
            );
            assert_eq!(started(out).await, expected, "internal {kind:?} {name}");
        }
    }

    // 3. Storage rebuild (`storage_rebuilds` moves without `db_mutations`):
    //    Initial permits every policy; Rerun refuses NEVER and permits all others
    //    because FileIds remain stable and no replacement job is scheduled.
    let mut rebuild_state = closed_state();
    let base = rebuild_state.snapshot_version();
    vlie_lsp_session::idle::rebuild(&mut rebuild_state);
    for ((name, policy), (allow_init, allow_rerun)) in policies.into_iter().zip([
        (true, false),
        (true, true),
        (true, true),
        (true, true),
        (true, true),
    ]) {
        let init = rerun_on_state(
            &mut rebuild_state,
            base,
            policy,
            StartKind::Initial,
            &prepare,
            Lease::default(),
        );
        assert_eq!(started(init).await, allow_init, "rebuild initial {name}");
        let rerun = rerun_on_state(
            &mut rebuild_state,
            base,
            policy,
            StartKind::Rerun,
            &prepare,
            Lease::default(),
        );
        assert_eq!(started(rerun).await, allow_rerun, "rebuild rerun {name}");
    }

    // 4. Workspace reload (`reloads` moves, then `indexed` marks index Ready):
    //    Only TO_COMPLETION (and AFTER_MEMBERSHIP) survive a file-id renumbering reload.
    let mut reload_state = closed_state();
    let base = reload_state.snapshot_version();
    reload_state.workspace.rebuilds.reloaded();
    indexed(&mut reload_state);
    for ((name, policy), expected) in policies.into_iter().zip([false, false, false, false, true]) {
        for kind in [StartKind::Initial, StartKind::Rerun] {
            let out = rerun_on_state(
                &mut reload_state,
                base,
                policy,
                kind,
                &prepare,
                Lease::default(),
            );
            assert_eq!(started(out).await, expected, "reload {kind:?} {name}");
        }
    }
}

/// When indexing fails, every parked `TO_COMPLETION` run and every new run
/// waiting on the index receives the exact `ResponseError` instead of running
/// against an empty database, until a new indexing round succeeds.
#[tokio::test(flavor = "multi_thread")]
async fn indexing_failed_propagates_response_error_to_parked_and_later_runs() {
    let mut state = closed_state();
    state.workspace.rebuilds.reloaded();
    let prepare = Arc::new(|_: &ServerState| |_: &VlieDatabase| 99u8);
    let started = state.snapshot_version();

    let (tx1, rx1) = oneshot::channel();
    let (tx2, rx2) = oneshot::channel();
    for tx in [tx1, tx2] {
        let wanted = wanted_run(
            tx,
            started,
            Reruns::TO_COMPLETION,
            StartKind::Initial,
            Arc::clone(&prepare),
            Lease::default(),
        );
        deliver_snapshot(&mut state, wanted);
    }
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

    indexing_failed(&mut state, ErrorCode::REQUEST_FAILED, "scan aborted".into());
    for rx in [rx1, rx2] {
        match rx.await.unwrap() {
            Rerun::Failed(err) => {
                assert_eq!(err.code, ErrorCode::REQUEST_FAILED);
                assert_eq!(err.message, "scan aborted");
            }
            other => panic!(
                "expected Rerun::Failed, got {}",
                matches!(other, Rerun::Refused)
            ),
        }
    }

    // Calling `indexed` without starting a new scan keeps the failure sticky.
    indexed(&mut state);
    assert!(!state.workspace.rebuilds.is_ready());
    let immediate = runs(
        &mut state,
        |_: &ServerState| |_: &VlieDatabase| 1u8,
        Reruns::TO_COMPLETION,
        None,
        None,
    )
    .await;
    match immediate {
        Err(Run::Failed(err)) => {
            assert_eq!(err.code, ErrorCode::REQUEST_FAILED);
            assert_eq!(err.message, "scan aborted");
        }
        _ => panic!("expected Run::Failed"),
    }

    // Non-index-waiting requests (`AFTER_EDITS`) are unaffected by `IndexState::Failed`,
    // and starting a fresh indexing round that completes restores `TO_COMPLETION`.
    let non_index = runs(
        &mut state,
        reused(|_: &VlieDatabase| 5u8),
        Reruns::AFTER_EDITS,
        None,
        None,
    )
    .await;
    assert!(matches!(non_index, Ok(5)));

    state.workspace.rebuilds.indexing();
    indexed(&mut state);
    assert!(state.workspace.rebuilds.is_ready());
    let recovered = runs(
        &mut state,
        reused(|_: &VlieDatabase| 42u8),
        Reruns::TO_COMPLETION,
        None,
        None,
    )
    .await;
    assert!(matches!(recovered, Ok(42)));
}

/// `Reruns::AFTER_MEMBERSHIP` parks while membership discovery is pending
/// even when the workspace index is already `Ready`, whereas `TO_COMPLETION`
/// runs immediately; settling discovery wakes the parked run.
#[tokio::test(flavor = "multi_thread")]
async fn after_membership_parks_on_discovery_while_to_completion_proceeds() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut state = closed_state();
    state.roots = vec![root.clone()];
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &root);
    assert!(state.workspace.rebuilds.is_ready());

    std::fs::write(root.join("B.java"), "class B {}").unwrap();
    vlie_lsp_session::disk_sync::reconcile_later(&mut state, Vec::new());
    assert!(state.workspace.membership.discovery_pending());

    let (mem_tx, mut mem_rx) = oneshot::channel();
    let mem_wanted = wanted_run(
        mem_tx,
        state.snapshot_version(),
        Reruns::AFTER_MEMBERSHIP,
        StartKind::Initial,
        Arc::new(|_: &ServerState| |_: &VlieDatabase| 1u8),
        Lease::default(),
    );
    deliver_snapshot(&mut state, mem_wanted);
    assert!(mem_rx.try_recv().is_err(), "AFTER_MEMBERSHIP must park");

    // A permit-holding `AFTER_MEMBERSHIP` turn returns `Rerun::Unindexed` instead of parking.
    let pool = Arc::new(Semaphore::new(1));
    let permit = Some(Arc::new(pool.clone().try_acquire_owned().unwrap()));
    let version_before = state.snapshot_version();
    let unindexed = rerun_on_state(
        &mut state,
        version_before,
        Reruns::AFTER_MEMBERSHIP,
        StartKind::Initial,
        &reused(|_: &VlieDatabase| 2u8),
        Lease::new(None, permit),
    );
    assert!(matches!(unindexed, Rerun::Unindexed));
    assert_eq!(pool.available_permits(), 1);

    // `TO_COMPLETION` does not wait for membership discovery when index is Ready.
    let (comp_tx, comp_rx) = oneshot::channel();
    let comp_version = state.snapshot_version();
    deliver_snapshot(
        &mut state,
        wanted_run(
            comp_tx,
            comp_version,
            Reruns::TO_COMPLETION,
            StartKind::Initial,
            Arc::new(|_: &ServerState| |_: &VlieDatabase| 3u8),
            Lease::default(),
        ),
    );
    let Ok(Rerun::Started { run, .. }) = comp_rx.await else {
        panic!("TO_COMPLETION must run immediately when index is Ready");
    };
    assert!(matches!(run.await, Run::Done(3)));

    reconcile_now(&mut state);
    let Ok(Rerun::Started { run, .. }) = mem_rx.await else {
        panic!("AFTER_MEMBERSHIP must resume once discovery finishes");
    };
    assert!(matches!(run.await, Run::Done(1)));
}
