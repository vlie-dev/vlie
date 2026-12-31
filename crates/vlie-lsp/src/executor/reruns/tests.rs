// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;
use salsa::Database;
use vlie_common::FileId;
use vlie_salsa::VlieDatabase;

use super::super::tests::{holding, occupied, write_within};
use super::super::{Lease, reused, start, start_on};
use super::*;
use crate::guard::{MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard, Update};

/// REQ-9922: an edit that lands while a request runs cancels the run,
/// and the request answers from a rerun on the edited text, never as
/// cancelled.
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_during_a_request_gets_an_answer_on_the_new_text() {
    let (answered, runs) = change_during_a_run(Reruns::AFTER_EDITS, 0, 0).await;
    assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
    assert_eq!(runs, 2);
}

/// REQ-9817: an internal change, such as a project reload, that lands
/// while a request runs answers it as cancelled, with no rerun.
#[tokio::test(flavor = "multi_thread")]
async fn an_internal_change_during_a_request_cancels_it() {
    let (answered, runs) = change_during_a_run(Reruns::AFTER_EDITS, 1, 0).await;
    assert!(matches!(answered, Err(Run::Cancelled)));
    assert_eq!(runs, 1);
}

/// REQ-9923: a job an internal change cancels, such as a publish the
/// new usage counts cancel after a save, runs again on the newer
/// revision and delivers, because nothing else does its work again.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_an_internal_change_cancels_still_delivers() {
    let (answered, runs) = change_during_a_run(Reruns::AFTER_INTERNAL, 1, 0).await;
    assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
    assert_eq!(runs, 2);
}

/// A job an edit cancels is dropped when the edit starts its own, and
/// runs again when no edit does its work.
#[tokio::test(flavor = "multi_thread")]
async fn a_job_an_edit_cancels_reruns_only_when_no_edit_redoes_it() {
    let (dropped, runs) = change_during_a_run(Reruns::AFTER_INTERNAL, 0, 0).await;
    assert!(matches!(dropped, Err(Run::Cancelled)));
    assert_eq!(runs, 1);
    let (answered, runs) = change_during_a_run(Reruns::ALWAYS, 0, 0).await;
    assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
    assert_eq!(runs, 2);
}

/// A semantic gate leaves every input as it was and starts no work again, so
/// whatever it cancels goes on, except a request the client asks again. A
/// change next to the gate decides as it does alone.
#[test]
fn every_run_but_a_never_rerun_one_goes_on_after_a_gate() {
    let started = SnapshotVersion::default();
    let gated = SnapshotVersion {
        gates: 1,
        ..started
    };
    for (reruns, after_gate, after_edit) in [
        (Reruns::NEVER, false, false),
        (Reruns::AFTER_EDITS, true, true),
        (Reruns::AFTER_INTERNAL, true, false),
        (Reruns::ALWAYS, true, true),
        (Reruns::TO_COMPLETION, true, true),
    ] {
        let permits = |version: SnapshotVersion| version.permits(started, reruns, StartKind::Rerun);
        assert_eq!(permits(gated), after_gate, "{reruns:?}");
        let edited = SnapshotVersion {
            db_mutations: 1,
            ..gated
        };
        assert_eq!(permits(edited), after_edit, "{reruns:?}");
        // A job that waits for its first snapshot keeps its place.
        assert!(gated.permits(started, reruns, StartKind::Initial));
    }
}

/// A state whose workspace a gate can take a turn on.
fn gateable() -> ServerState {
    use std::collections::{BTreeMap, BTreeSet};

    let mut state = ServerState::for_test();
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

/// Gives a gate a turn whose write waits until the snapshots of `state` go.
fn gate(state: &mut ServerState) {
    state
        .gate_turn(state.workspace.db_mutations, |workspace| {
            workspace.db.gc_sweep();
        })
        .unwrap();
}

/// A request that is never run again names the gate that cancelled its run.
/// One that would have gone on after the gate doesn't, because what refused
/// its rerun, here a server that is shutting down, came later.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_run_a_gate_ended_names_the_gate() {
    for (reruns, gated) in [(Reruns::NEVER, true), (Reruns::AFTER_EDITS, false)] {
        let mut state = gateable();
        let (started, wait_started) = mpsc::channel();
        let work = reused(move |db: &VlieDatabase| {
            started.send(()).unwrap();
            loop {
                db.unwind_if_revision_cancelled();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let run = runs::<(), _, _>(&mut state, work, reruns, None, None);
        wait_started.recv().unwrap();
        gate(&mut state);
        let ended = run.await;
        assert_eq!(matches!(ended, Err(Run::Gated(_))), gated, "{reruns:?}");
        assert_eq!(matches!(ended, Err(Run::Cancelled)), !gated, "{reruns:?}");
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

/// REQ-9865: a reload gives every file a new id, so a job prepared
/// before it never runs again, its indexing starting its own, while a
/// request the client can't send again runs on after it.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_reload_only_a_request_to_completion_runs_again() {
    for reruns in [Reruns::AFTER_INTERNAL, Reruns::ALWAYS] {
        let (dropped, runs) = change_during_a_run(reruns, 1, 1).await;
        assert!(matches!(dropped, Err(Run::Cancelled)), "{reruns:?}");
        assert_eq!(runs, 1);
    }
    let (answered, runs) = change_during_a_run(Reruns::TO_COMPLETION, 1, 1).await;
    assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
    assert_eq!(runs, 2);
}

/// REQ-8309: a request that meets a propagated panic ends with it at
/// once, rerunning nothing, because a rerun on the same revision meets
/// it again.
#[tokio::test]
async fn a_propagated_panic_ends_the_request_without_a_rerun() {
    let reruns = AtomicUsize::new(0);
    let propagated: Started<u8> = Box::pin(async { Run::Propagated });
    let ended = with_reruns(
        Some(propagated),
        SnapshotVersion::default(),
        Reruns::AFTER_EDITS,
        None,
        None,
        |_, _, _| {
            reruns.fetch_add(1, Ordering::SeqCst);
            async { None }
        },
    )
    .await;
    assert!(matches!(ended, Err(Run::Propagated)));
    assert_eq!(reruns.load(Ordering::SeqCst), 0);
}

/// REQ-1299: a request the client cancelled while its rerun waited for
/// the main loop takes no snapshot and prepares no work at its turn.
#[test]
fn a_cancelled_request_takes_no_snapshot_at_its_turn() {
    let mut state = ServerState::for_test();
    let prepared = Arc::new(AtomicUsize::new(0));
    let counted = prepared.clone();
    let prepare = move |_: &ServerState| {
        counted.fetch_add(1, Ordering::SeqCst);
        |_: &VlieDatabase| ()
    };
    let (sender, receiver) = oneshot::channel::<Rerun<()>>();
    drop(receiver);
    let started = SnapshotVersion::current(&state);
    let wanted = wanted_run(
        sender,
        started,
        Reruns::AFTER_EDITS,
        StartKind::Rerun,
        Arc::new(prepare),
        Lease::default(),
    );
    take_turn(&mut state, wanted);
    assert_eq!(prepared.load(Ordering::SeqCst), 0);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}

/// Canceling an index wait releases its captured preparation immediately,
/// even while the scan is still running.
#[test]
fn a_cancelled_parked_run_releases_its_captures() {
    let mut state = ServerState::for_test();
    state.workspace.rebuilds.reloaded();
    let captured = Arc::new(());
    let owned = captured.clone();
    let wanted = SnapshotWanted::new(true, false, move |_| drop(owned));
    let pending = wanted.pending();
    take_turn(&mut state, wanted);
    assert_eq!(Arc::strong_count(&captured), 2);
    drop(pending);
    assert_eq!(Arc::strong_count(&captured), 1);
    assert!(!state.workspace.rebuilds.waiting[0].wanted.is_pending());
}

/// A peer that completes indexing must not prepare another connection's
/// work with the peer's settings and position encoding.
#[test]
fn a_parked_run_never_executes_on_the_indexing_peer() {
    let mut origin = ServerState::for_test();
    let mut peer = ServerState::for_test();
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
        SnapshotVersion::current(&origin),
        Reruns::TO_COMPLETION,
        StartKind::Initial,
        Arc::new(prepare),
        Lease::default(),
    );
    take_turn(&mut origin, wanted);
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
    let original = ServerState::for_test();
    let mut replacement = ServerState::for_test();
    assert_eq!(
        SnapshotVersion::current(&original),
        SnapshotVersion::current(&replacement),
    );
    let (sender, receiver) = oneshot::channel();
    let mut wanted = wanted_run(
        sender,
        SnapshotVersion::current(&original),
        Reruns::AFTER_EDITS,
        StartKind::Initial,
        Arc::new(|_: &ServerState| |_: &VlieDatabase| ()),
        Lease::default(),
    );
    let route = SnapshotRoute::new(&original);
    wanted.workspace = Some(route.workspace);
    take_turn(&mut replacement, wanted);
    assert!(receiver.blocking_recv().is_err());
    assert_eq!(replacement.workspace.db.outstanding_snapshots(), 0);
}

/// The same preparation panic is a request failure even when the work
/// arrived as a deferred event instead of synchronous dispatch.
#[tokio::test]
async fn deferred_preparation_panics_report_a_request_failure() {
    let mut state = ServerState::for_test();
    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        SnapshotVersion::current(&state),
        Reruns::AFTER_EDITS,
        StartKind::Initial,
        Arc::new(|_: &ServerState| -> fn(&VlieDatabase) { panic!("broken preparation") }),
        Lease::default(),
    );
    take_turn(&mut state, wanted);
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
    let mut state = ServerState::for_test();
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
    take_turn(&mut state, wanted);
    assert!(prepared.lock().is_empty(), "it waits for the index");
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

    indexed(&mut state);
    assert_eq!(*prepared.lock(), [false]);
    let Ok(Rerun::Started { run, .. }) = receiver.await else {
        panic!("the run was refused after the index was built");
    };
    assert!(matches!(run.await, Run::Done(7)));
}

/// REQ-9895: a flush must take its snapshot after a pending discovery
/// places a newly saved source, even if shutdown arrives first.
#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_flush_waits_for_membership_discovery() {
    use vlie_salsa::Db as _;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut state = ServerState::for_test();
    state.roots = vec![root.clone()];
    std::fs::write(root.join("Z.java"), "class Z {}").unwrap();
    vlie_workspace::bootstrap_workspace(&mut state.workspace.db, &mut state.workspace.vfs, &root);
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    std::fs::write(root.join("B.kt"), "class B").unwrap();
    crate::disk_sync::reconcile_later(&mut state, Vec::new());

    let prepared = Arc::new(AtomicUsize::new(0));
    let counted = prepared.clone();
    let prepare = move |state: &ServerState| {
        counted.fetch_add(1, Ordering::SeqCst);
        let files: Vec<_> = state
            .workspace
            .db
            .workspace()
            .unwrap()
            .files(&state.workspace.db)
            .iter()
            .map(|&file| state.workspace.vfs.file_path(file).to_path_buf())
            .collect();
        move |_: &VlieDatabase| files
    };
    let initial = runs(
        &mut state,
        prepare.clone(),
        Reruns::AFTER_MEMBERSHIP,
        None,
        None,
    );
    assert_eq!(
        prepared.load(Ordering::SeqCst),
        0,
        "shutdown prepared before discovery"
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    drop(initial);

    let (sender, receiver) = oneshot::channel();
    let wanted = wanted_run(
        sender,
        SnapshotVersion::current(&state),
        Reruns::AFTER_MEMBERSHIP,
        StartKind::Initial,
        Arc::new(prepare),
        Lease::default(),
    );
    take_turn(&mut state, wanted);
    assert_eq!(
        prepared.load(Ordering::SeqCst),
        0,
        "shutdown must remain parked"
    );
    crate::disk_sync::reconcile_now(&mut state);
    assert_eq!(prepared.load(Ordering::SeqCst), 1);
    let Ok(Rerun::Started { run, .. }) = receiver.await else {
        panic!("shutdown did not resume after discovery");
    };
    assert!(
        matches!(run.await, Run::Done(files) if files == [root.join("A.java"), root.join("B.kt"), root.join("Z.java")])
    );
}

/// REQ-1300, REQ-9865: a run whose turn comes with a background permit
/// while the index is built gives the permit back, unstarted, so
/// indexing and other background work never wait on a run that itself
/// waits for the index.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_gives_its_permit_back_while_the_index_is_built() {
    let mut state = ServerState::for_test();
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
        !wanted.waits_for_index,
        "a run holding a permit never parks"
    );
    take_turn(&mut state, wanted);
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
    let mut state = ServerState::for_test();
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let prepare =
        reused(move |db: &VlieDatabase| db.lookup_file(file).unwrap().content(db).to_string());
    let started = SnapshotVersion::current(&state);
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

/// Run work that reruns as `reruns` allows and whose first run waits
/// for a change to `class B {}`, which the main loop reports with
/// `internal_changes` internal changes and `reloads` reloads; returns
/// the work's outcome and how many runs it took.
async fn change_during_a_run(
    reruns: Reruns,
    internal_changes: u64,
    reloads: u64,
) -> (Result<String, Run<String>>, usize) {
    let file = FileId::new(0);
    let db = holding(VlieDatabase::new(), file, "class A {}");
    let runs = Arc::new(AtomicUsize::new(0));
    let (started, wait_started) = mpsc::channel();
    let started = Mutex::new(started);
    let counted = runs.clone();
    let work = Arc::new(move |db: &VlieDatabase| {
        if counted.fetch_add(1, Ordering::SeqCst) == 0 {
            let _ = started.lock().send(());
            // Spin until the edit cancels this snapshot.
            loop {
                db.unwind_if_revision_cancelled();
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        db.lookup_file(file).unwrap().content(db).to_string()
    });
    let run_of = {
        let work = work.clone();
        move || {
            let work = work.clone();
            move |db: &VlieDatabase| work(db)
        }
    };
    let newer: Arc<Mutex<Option<(VlieDatabase, SnapshotVersion)>>> = Arc::default();
    let handed = newer.clone();
    let rerun_of = run_of.clone();
    let guard = Arc::new(Mutex::new(SnapshotGuard::default()));
    let rerun_guard = guard.clone();
    // As the main loop does, start the rerun once the edit is in.
    let fresh = move |started, kind, permit| {
        let handed = handed.clone();
        let work = rerun_of();
        let guard = rerun_guard.clone();
        async move {
            loop {
                let taken = handed.lock().take();
                if let Some((snapshot, version)) = taken {
                    if !version.permits(started, reruns, kind) {
                        return Some((Rerun::Refused, permit));
                    }
                    let mut guard = guard.lock();
                    return Some((
                        Rerun::Started {
                            run: start(snapshot, work, &mut guard, Lease::default()),
                            version,
                        },
                        permit,
                    ));
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    };
    let first = {
        let mut guard = guard.lock();
        start(db.clone(), run_of(), &mut guard, Lease::default())
    };
    let request = tokio::spawn(with_reruns(
        Some(first),
        SnapshotVersion::default(),
        reruns,
        None,
        None,
        fresh,
    ));
    tokio::task::spawn_blocking(move || {
        wait_started.recv().unwrap();
        // The edit waits for the running snapshot to unwind and drop.
        let db = write_within(db, file, "class B {}");
        let version = SnapshotVersion {
            internal_changes,
            reloads,
            db_mutations: 0,
            gates: 0,
            ..SnapshotVersion::default()
        };
        *newer.lock() = Some((db.clone(), version));
        db
    })
    .await
    .unwrap();
    let answered = request.await.unwrap();
    (answered, runs.load(Ordering::SeqCst))
}
