// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use futures::executor::block_on;
use gen_lsp_types::Uri;
use tokio::sync::Semaphore;
use vlie_core::FileId;
use vlie_lsp_execution::{Lease, Work, start, start_on};
use vlie_lsp_protocol::cancellation::revision_cancelled;
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::snapshots::{MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard};
use vlie_lsp_scheduling::superseding::{CancelHandle, Superseding};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::{Cancelled, VlieDatabase};
use vlie_test_mocks::scheduling::{hold_until_cancelled, holding, occupied, text_of, write_within};

const FILE: FileId = FileId::new(0);

fn scheduler() -> Scheduler {
    Scheduler::new(1, 1).unwrap()
}

/// Work that records that it ran.
fn recording() -> (Arc<AtomicBool>, impl FnOnce(&VlieDatabase) + Send + 'static) {
    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    (ran, move |_: &VlieDatabase| {
        flag.store(true, Ordering::SeqCst);
    })
}

/// Unwind as a query does that waited on another thread's query, which
/// unwound.
fn propagate() -> ! {
    std::panic::resume_unwind(Box::new(Cancelled::PropagatedPanic))
}

/// The work reads the revision it was started on.
#[test]
fn work_answers_from_the_snapshot_it_was_started_on() {
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let mut guard = SnapshotGuard::default();
    let run = start_on(
        &scheduler(),
        db,
        |db: &VlieDatabase| text_of(db, FILE),
        &mut guard,
        Lease::default(),
    );
    assert!(matches!(block_on(run), Run::Done(text) if text == "class A {}"));
}

/// An edit waits for every snapshot, so a run has dropped its own by the
/// time its outcome arrives, whatever the outcome is.
#[test]
fn a_run_drops_its_snapshot_before_it_replies() {
    type RunCase = (&'static str, fn(&VlieDatabase), fn(&Run<()>) -> bool);
    let works: [RunCase; 4] = [
        ("done", |_| (), |run| matches!(run, Run::Done(()))),
        (
            "a panic",
            |_| std::panic::resume_unwind(Box::new("boom")),
            |run| matches!(run, Run::Panicked(message) if message == "boom"),
        ),
        (
            "a cancellation",
            |_| std::panic::resume_unwind(Box::new(Cancelled::PendingWrite)),
            |run| matches!(run, Run::Cancelled),
        ),
        (
            "a propagated panic",
            |_| propagate(),
            |run| matches!(run, Run::Propagated),
        ),
    ];
    let scheduler = scheduler();
    for (name, work, expected) in works {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let run = block_on(start_on(
            &scheduler,
            db.clone(),
            work,
            &mut guard,
            Lease::default(),
        ));
        assert!(expected(&run), "{name}");
        assert_eq!(db.outstanding_snapshots(), 0, "{name}");
    }
}

/// REQ-8796: a write past 16 live snapshots drops the snapshot of a run
/// still queued for a busy thread, so the write completes while the
/// thread stays busy, and the run, once a thread takes it, ends
/// cancelled without running.
#[test]
fn a_queued_run_the_guard_sheds_never_holds_up_a_write() {
    let (scheduler, release) = occupied();
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let mut guard = SnapshotGuard::default();
    let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS).map(|_| db.clone()).collect();
    let (ran, work) = recording();
    let run = start_on(&scheduler, db.clone(), work, &mut guard, Lease::default());
    assert_eq!(db.outstanding_snapshots(), 17);

    assert_eq!(guard.breach(Instant::now()).released, 1);
    drop(held);
    let db = write_within(db, FILE, "class B {}");
    assert_eq!(text_of(&db, FILE), "class B {}");

    release.send(()).unwrap();
    assert!(matches!(block_on(run), Run::Cancelled));
    assert!(!ran.load(Ordering::SeqCst), "the shed run ran");
}

/// REQ-1355: superseding a run still queued for a busy analysis thread
/// releases its unclaimed database snapshot immediately and skips running
/// the worker closure once a thread becomes free.
#[test]
fn superseding_releases_unclaimed_snapshot_and_skips_worker() {
    let (scheduler, release) = occupied();
    let db = VlieDatabase::new();
    let mut guard = SnapshotGuard::default();
    let tracker = Superseding::default();
    let uri = Uri::from("file:///queued/A.java");
    let first = tracker.begin(&uri);
    let (ran, work) = recording();
    let lease = Lease::new(Some(first.cancel), None);
    let run = start_on(&scheduler, db.clone(), work, &mut guard, lease);
    assert_eq!(db.outstanding_snapshots(), 1);

    let _newer = tracker.begin(&uri);
    assert_eq!(
        db.outstanding_snapshots(),
        0,
        "superseding must drop the unclaimed snapshot immediately"
    );
    release.send(()).unwrap();
    assert!(matches!(block_on(run), Run::Cancelled));
    assert!(!ran.load(Ordering::SeqCst), "the superseded run ran");
}

/// REQ-1355: a request superseded before its run starts hands no snapshot
/// over, runs nothing, and gives its permit back at once.
#[test]
fn a_superseded_request_starts_nothing() {
    let (scheduler, release) = occupied();
    for on_the_bound_scheduler in [true, false] {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let pool = Arc::new(Semaphore::new(1));
        let permit = Arc::new(pool.clone().try_acquire_owned().unwrap());
        let cancel = CancelHandle::untracked();
        cancel.cancel_work();
        let lease = Lease::new(Some(cancel), Some(permit));
        assert!(lease.is_cancelled());
        let (ran, work) = recording();
        let run = if on_the_bound_scheduler {
            let _entered = scheduler.enter(Lane::Interactive);
            start(db.clone(), work, &mut guard, lease)
        } else {
            start_on(&scheduler, db.clone(), work, &mut guard, lease)
        };
        // Every worker is occupied, so none of this waits for one.
        assert_eq!(db.outstanding_snapshots(), 0);
        assert_eq!(pool.available_permits(), 1);
        assert!(matches!(block_on(run), Run::Cancelled));
        assert!(!ran.load(Ordering::SeqCst));
    }
    release.send(()).unwrap();
}

/// REQ-1300: a run that holds a background permit is queued behind the
/// requests a user waits on, which hold none.
#[test]
fn a_run_with_a_permit_runs_in_the_background_lane() {
    let scheduler = scheduler();
    let pool = Arc::new(Semaphore::new(1));
    let permit = Arc::new(pool.try_acquire_owned().unwrap());
    for (permit, lane) in [(None, Lane::Interactive), (Some(permit), Lane::Background)] {
        let lease = Lease::new(None, permit);
        assert_eq!(lease.holds_permit(), lane == Lane::Background);
        let mut guard = SnapshotGuard::default();
        let run = start_on(
            &scheduler,
            VlieDatabase::new(),
            |_: &VlieDatabase| Scheduler::current().map(|(_, lane)| lane),
            &mut guard,
            lease,
        );
        assert!(
            matches!(block_on(run), Run::Done(Some(found)) if found == lane),
            "{lane:?}"
        );
    }
}

/// REQ-1300: a request the client gave up drops its future, and its worker
/// still counts against the background budget until the work exits.
#[tokio::test]
async fn an_abandoned_run_keeps_its_permit_until_its_work_exits() {
    let pool = Arc::new(Semaphore::new(1));
    let permit = Arc::new(pool.clone().try_acquire_owned().unwrap());
    let (started, wait_started) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let scheduler = scheduler();
    let mut guard = SnapshotGuard::default();
    let run = start_on(
        &scheduler,
        VlieDatabase::new(),
        move |_: &VlieDatabase| {
            started.send(()).unwrap();
            let _ = wait_release.recv();
        },
        &mut guard,
        Lease::new(None, Some(permit)),
    );
    wait_started.recv().unwrap();
    drop(run);
    assert_eq!(pool.available_permits(), 0);
    drop(release);
    assert!(pool.acquire().await.is_ok());
}

/// REQ-1300: a run gives its permit back before its outcome arrives, also
/// when the work panics.
#[test]
fn a_finished_run_gave_its_permit_back() {
    let works: [fn(&VlieDatabase); 2] = [|_| (), |_| std::panic::resume_unwind(Box::new("boom"))];
    let scheduler = scheduler();
    for work in works {
        let pool = Arc::new(Semaphore::new(1));
        let permit = Arc::new(pool.clone().try_acquire_owned().unwrap());
        block_on(start_on(
            &scheduler,
            VlieDatabase::new(),
            work,
            &mut SnapshotGuard::default(),
            Lease::new(None, Some(permit)),
        ));
        assert_eq!(pool.available_permits(), 1);
    }
}

/// REQ-8309: Salsa's `PropagatedPanic` while a write waits on the revision
/// is a cancellation: the query the run waited on unwound for that write.
/// Without one it is a panic, which no rerun on the revision clears.
#[test]
fn a_propagated_panic_while_a_write_waits_is_a_cancellation() {
    let scheduler = scheduler();
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    // The other thread's query unwinds once the write is pending, and
    // this run's query unwinds with it.
    let work = |snapshot: &VlieDatabase| loop {
        if revision_cancelled(snapshot) {
            propagate();
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut guard = SnapshotGuard::default();
    let run = start_on::<(), _>(&scheduler, db.clone(), work, &mut guard, Lease::default());
    let _db = write_within(db, FILE, "class B {}");
    assert!(matches!(block_on(run), Run::Cancelled));
}

/// Salsa's `PropagatedPanic` during a stale lazy load is a cancellation,
/// not a propagated internal-error panic.
#[test]
fn a_propagated_panic_during_a_stale_lazy_load_is_a_cancellation() {
    let db = VlieDatabase::new();
    vlie_salsa::Db::mark_stale_load(&db);
    let mut guard = SnapshotGuard::default();
    let run = start_on::<(), _>(
        &scheduler(),
        db,
        |_: &VlieDatabase| propagate(),
        &mut guard,
        Lease::default(),
    );
    assert!(matches!(block_on(run), Run::Cancelled));
}

/// An edit the main loop applies right after starting work never waits
/// for the runtime to poll that work: a task spawned from the main loop
/// waits in its own thread's queue, so a snapshot it held would hold up
/// the edit that holds up the thread.
#[test]
fn an_edit_never_waits_on_work_nobody_polled() {
    let scheduler = scheduler();
    let db = holding(VlieDatabase::new(), FILE, "class A {}");
    let (started, _) = mpsc::channel();
    let mut guard = SnapshotGuard::default();
    // Started and never polled, as on a main loop that doesn't yield.
    let pending = start_on(
        &scheduler,
        db.clone(),
        move |db: &VlieDatabase| hold_until_cancelled(db, &started),
        &mut guard,
        Lease::default(),
    );
    let db = write_within(db, FILE, "class B {}");
    assert_eq!(text_of(&db, FILE), "class B {}");
    assert!(matches!(block_on(pending), Run::Cancelled));
}

/// REQ-1300: work of a served session runs on the scheduler its main loop
/// is bound to.
#[test]
fn work_starts_on_the_scheduler_of_its_thread() {
    let scheduler = scheduler();
    let mut guard = SnapshotGuard::default();
    let run = {
        let _entered = scheduler.enter(Lane::Interactive);
        start(
            VlieDatabase::new(),
            |_: &VlieDatabase| Scheduler::current().map(|(ran_on, _)| ran_on.background().0),
            &mut guard,
            Lease::default(),
        )
    };
    let Run::Done(Some(ran_on)) = block_on(run) else {
        panic!("the work ran on no scheduler");
    };
    assert!(Arc::ptr_eq(&ran_on, &scheduler.background().0));
}

/// Work with a policy of its own gets its snapshot and its lease, and its
/// outcome is passed on. A panic it doesn't classify itself still ends only
/// its run.
#[test]
fn custom_work_classifies_its_own_run() {
    struct Custom(Option<u8>);

    impl Work for Custom {
        type Output = (bool, String);

        fn run(self, snapshot: VlieDatabase, lease: &Lease) -> Run<Self::Output> {
            match self.0 {
                Some(panic) => std::panic::resume_unwind(Box::new(format!("panic {panic}"))),
                None => Run::Done((lease.holds_permit(), text_of(&snapshot, FILE))),
            }
        }
    }

    let scheduler = scheduler();
    let run = |work| {
        let pool = Arc::new(Semaphore::new(1));
        let permit = Arc::new(pool.try_acquire_owned().unwrap());
        block_on(start_on(
            &scheduler,
            holding(VlieDatabase::new(), FILE, "class A {}"),
            work,
            &mut SnapshotGuard::default(),
            Lease::new(None, Some(permit)),
        ))
    };
    assert!(
        matches!(run(Custom(None)), Run::Done((true, ref text)) if text == "class A {}"),
        "the work saw its lease and snapshot"
    );
    assert!(matches!(run(Custom(Some(3))), Run::Panicked(message) if message == "panic 3"));
}
