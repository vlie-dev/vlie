// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use salsa::Database;
use tokio::sync::oneshot;
use vlie_core::FileId;
use vlie_lsp_protocol::cancellation::revision_cancelled;
use vlie_lsp_scheduling::execution::{Run, Started, analysis_scheduler};
use vlie_lsp_scheduling::snapshots::{MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard};
use vlie_lsp_execution::{Lease, Work, start_on};
use vlie_lsp_session::executor::on_snapshot;
use vlie_lsp_session::guard::Update;
use vlie_lsp_tests::scheduling::{holding, occupied, write_within};
use vlie_salsa::VlieDatabase;

fn start<T: Send + 'static, W: Work<Output = T>>(
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> Started<T> {
    let scheduler = analysis_scheduler().unwrap();
    start_on(&scheduler, snapshot, work, guard, lease)
}

/// The shared pool holds two threads per job and at least four.
#[test]
fn the_analysis_thread_cap_follows_the_jobs() {
    for (jobs, threads) in [(1, 4), (2, 4), (6, 12)] {
        let scheduler =
            vlie_lsp_scheduling::priority::scheduler(vlie_analysis::Jobs::pool(jobs)).unwrap();
        assert_eq!(scheduler.threads(), threads);
    }
}

/// REQ-8796: a write past 16 live snapshots drops the snapshot of a run
/// still queued for a busy thread, so the write completes while the
/// thread stays busy, and the run, once a thread takes it, ends
/// cancelled without running.
#[tokio::test(flavor = "multi_thread")]
async fn a_queued_run_the_guard_sheds_never_holds_up_a_write() {
    let (runtime, release) = occupied();
    let file = FileId::new(0);
    let mut state = vlie_lsp_tests::state::closed_state();
    state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
    let ran = Arc::new(AtomicBool::new(false));
    let ran_flag = ran.clone();
    let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let snapshot = state.snapshot();
    let run = start_on(
        &runtime,
        snapshot,
        move |_: &VlieDatabase| ran_flag.store(true, Ordering::SeqCst),
        &mut state.workspace.snapshots,
        Lease::default(),
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 17);

    state.before_db_mutation(Update::Document);
    drop(held);
    let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
    let db = write_within(db, file, "class B {}");
    assert_eq!(
        db.lookup_file(file).unwrap().content(&db).as_ref(),
        "class B {}"
    );

    let _ = release.send(());
    assert!(matches!(run.await, Run::Cancelled));
    assert!(!ran.load(Ordering::SeqCst), "the shed run ran");
    drop(runtime);
}

/// A reload cancels work on the old database before it reassigns file
/// ids.
#[tokio::test]
async fn reload_cancels_the_old_revision() {
    let mut state = vlie_lsp_tests::state::closed_state();
    let (entered, wait) = oneshot::channel();
    let entered = Mutex::new(Some(entered));
    let work = move |snapshot: &VlieDatabase| {
        if let Some(entered) = entered.lock().take() {
            let _ = entered.send(());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            snapshot.unwind_if_revision_cancelled();
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let snapshot = state.snapshot();
    let run = start(
        snapshot,
        work,
        &mut state.workspace.snapshots,
        Lease::default(),
    );
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap()
        .unwrap();
    state.reload();
    assert!(matches!(run.await, Run::Cancelled));
}

/// Unwind as a query does that waited on another thread's query, which
/// unwound.
fn propagate() -> ! {
    std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
}

/// REQ-8309: Salsa's `PropagatedPanic` while no write waits on the
/// revision is a propagated panic, which no rerun on the revision
/// clears.
#[tokio::test(flavor = "multi_thread")]
async fn a_propagated_panic_with_no_write_waiting_is_a_panic() {
    let mut guard = SnapshotGuard::default();
    let run = start::<(), _>(
        VlieDatabase::new(),
        |_: &VlieDatabase| propagate(),
        &mut guard,
        Lease::default(),
    );
    assert!(matches!(run.await, Run::Propagated));
}

/// Salsa's `PropagatedPanic` while a write waits on the revision is a
/// cancellation: the query the run waited on unwound for that write.
#[tokio::test(flavor = "multi_thread")]
async fn a_propagated_panic_while_a_write_waits_is_a_cancellation() {
    let file = FileId::new(0);
    let db = holding(VlieDatabase::new(), file, "class A {}");
    // The other thread's query unwinds once the write is pending, and
    // this run's query unwinds with it.
    let work = |snapshot: &VlieDatabase| loop {
        if revision_cancelled(snapshot) {
            propagate();
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut guard = SnapshotGuard::default();
    let run = start::<(), _>(db.clone(), work, &mut guard, Lease::default());
    let write = tokio::task::spawn_blocking(move || write_within(db, file, "class B {}"));
    assert!(matches!(run.await, Run::Cancelled));
    write.await.unwrap();
}

/// Salsa's `PropagatedPanic` during a stale lazy load is a cancellation,
/// not a propagated internal-error panic.
#[tokio::test(flavor = "multi_thread")]
async fn a_propagated_panic_during_a_stale_lazy_load_is_a_cancellation() {
    let db = VlieDatabase::new();
    vlie_salsa::Db::mark_stale_load(&db);
    let mut guard = SnapshotGuard::default();
    let run = start::<(), _>(
        db,
        |_: &VlieDatabase| propagate(),
        &mut guard,
        Lease::default(),
    );
    assert!(matches!(run.await, Run::Cancelled));
}

/// An edit the main loop applies right after starting work never waits
/// for the runtime to poll that work: a task spawned from the main loop
/// waits in its own thread's queue, so a snapshot it held would hold up
/// the edit that holds up the thread.
#[test]
fn an_edit_never_waits_on_work_nobody_polled() {
    let file = FileId::new(0);
    let db = holding(VlieDatabase::new(), file, "class A {}");
    let work = move |db: &VlieDatabase| loop {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(Duration::from_millis(1));
    };
    // Started and never polled, as on a main loop that doesn't yield.
    let mut guard = SnapshotGuard::default();
    let pending = start::<(), _>(db.clone(), work, &mut guard, Lease::default());
    let db = write_within(db, file, "class B {}");
    drop(pending);
    drop(db);
}

/// REQ-1299: dropping an ordinary request must release its queued
/// snapshot even when no analysis worker is free.
#[test]
fn cancelling_an_ordinary_request_releases_its_queued_snapshot() {
    use gen_lsp_types::HoverRequest;
    use vlie_runtime::scheduler::Lane;

    let (runtime, release) = occupied();
    let _entered = runtime.enter(Lane::Interactive);
    let mut state = vlie_lsp_tests::state::closed_state();
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let run = on_snapshot::<HoverRequest, _, _>(&mut state, 0, |_| 42);
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
    drop(run);
    let remaining = state.workspace.db.outstanding_snapshots();
    // Release the workers before asserting, including on failure.
    release.send(()).unwrap();
    assert_eq!(remaining, 0);
}
