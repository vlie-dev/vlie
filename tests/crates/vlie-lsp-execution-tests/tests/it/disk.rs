// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::resume_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use futures::poll;
use tokio::sync::{Semaphore, oneshot};
use vlie_lsp_execution::disk::{DiskAdmissionError, admit_disk, run_job};
use vlie_lsp_scheduling::execution::Run;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::Cancelled;

fn scheduler() -> Scheduler {
    Scheduler::new(1, 1).unwrap()
}

/// Disk work whose start the test sees and whose end it decides.
fn held() -> (
    oneshot::Receiver<()>,
    mpsc::Sender<()>,
    impl FnOnce() + Send + 'static,
) {
    let (started, wait_started) = oneshot::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let work = move || {
        let _ = started.send(());
        let _ = wait_release.recv();
    };
    (wait_started, release, work)
}

/// REQ-1300: disk work runs behind interactive requests and holds its
/// permit exactly while it runs.
#[tokio::test]
async fn disk_work_holds_a_permit_in_the_background_lane() {
    let pool = Arc::new(Semaphore::new(2));
    let seen = pool.clone();
    let admitted = admit_disk(scheduler(), pool.clone(), move || {
        let lane = Scheduler::current().map(|(_, lane)| lane);
        (lane, seen.available_permits())
    });
    let (lane, free) = admitted.await.unwrap();
    assert_eq!(lane, Some(Lane::Background));
    assert_eq!(free, 1);
    assert_eq!(pool.available_permits(), 2);
}

/// REQ-1300: work past the limit waits until a worker ends, and runs then.
#[tokio::test]
async fn work_past_the_limit_waits_for_a_permit() {
    let scheduler = scheduler();
    let pool = Arc::new(Semaphore::new(1));
    let (started, release, work) = held();
    let first = tokio::spawn(admit_disk(scheduler.clone(), pool.clone(), work));
    started.await.unwrap();

    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    let mut second = Box::pin(admit_disk(scheduler, pool.clone(), move || {
        flag.store(true, Ordering::SeqCst);
    }));
    assert!(poll!(&mut second).is_pending());
    assert!(!ran.load(Ordering::SeqCst));
    release.send(()).unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap();
    assert!(ran.load(Ordering::SeqCst));
}

/// REQ-1300: a worker whose caller stopped waiting still reads the disk, so
/// it keeps its permit until it ends.
#[tokio::test]
async fn an_abandoned_worker_keeps_its_permit_until_it_ends() {
    let pool = Arc::new(Semaphore::new(1));
    let (started, release, work) = held();
    let caller = tokio::spawn(admit_disk(scheduler(), pool.clone(), work));
    started.await.unwrap();
    caller.abort();
    assert!(caller.await.unwrap_err().is_cancelled());
    assert_eq!(pool.available_permits(), 0);
    release.send(()).unwrap();
    assert!(pool.acquire().await.is_ok());
}

/// A caller that gives up before its work was admitted leaves nothing to
/// run and no permit taken.
#[tokio::test]
async fn work_abandoned_before_admission_never_runs() {
    let scheduler = scheduler();
    let pool = Arc::new(Semaphore::new(0));
    let (sender, ran) = mpsc::channel::<()>();
    let mut abandoned = Box::pin(admit_disk(scheduler, pool.clone(), move || sender.send(())));
    assert!(poll!(&mut abandoned).is_pending());
    drop(abandoned);
    assert!(ran.recv().is_err(), "the work is gone unrun");
    pool.add_permits(1);
    assert_eq!(pool.available_permits(), 1);
}

/// A closed pool admits nothing, whether the work came before or after.
#[tokio::test]
async fn a_closed_pool_refuses_the_work() {
    let scheduler = scheduler();
    let pool = Arc::new(Semaphore::new(0));
    let work = || panic!("the refused work ran");
    let mut waiting = Box::pin(admit_disk::<()>(scheduler.clone(), pool.clone(), work));
    assert!(poll!(&mut waiting).is_pending());
    pool.close();
    let late = admit_disk::<()>(scheduler, pool, work);
    for refused in [waiting.await, late.await] {
        assert!(matches!(
            refused,
            Err(DiskAdmissionError::AdmissionClosed(_))
        ));
    }
}

/// A panic in disk work is reported with its message, gives the permit
/// back, and leaves the worker to the next job.
#[tokio::test]
async fn a_panic_in_disk_work_fails_only_that_work() {
    let scheduler = scheduler();
    let pool = Arc::new(Semaphore::new(1));
    for panic in 0..=scheduler.threads() {
        let failed = admit_disk::<()>(scheduler.clone(), pool.clone(), move || {
            resume_unwind(Box::new(format!("panic {panic}")))
        });
        let expected = format!("panic {panic}");
        assert!(matches!(
            failed.await,
            Err(DiskAdmissionError::WorkerPanicked(message)) if message == expected
        ));
        assert_eq!(pool.available_permits(), 1);
    }
    assert_eq!(admit_disk(scheduler, pool, || 7).await.unwrap(), 7);
}

/// A disk job that Salsa cancelled has no result and no fault, and one that
/// panicked reports it. A panic passed on from another thread is a panic:
/// the job has no revision a write could have cancelled.
#[test]
fn a_disk_job_tells_a_cancellation_from_a_panic() {
    assert!(matches!(run_job(|| 3), Run::Done(3)));
    for cancelled in [Cancelled::PendingWrite, Cancelled::Local] {
        let shown = format!("{cancelled:?}");
        let run = run_job::<()>(|| resume_unwind(Box::new(cancelled)));
        assert!(matches!(run, Run::Cancelled), "{shown}");
    }
    let panicked = run_job::<()>(|| resume_unwind(Box::new("disk gone")));
    assert!(matches!(panicked, Run::Panicked(message) if message == "disk gone"));
    let propagated = run_job::<()>(|| resume_unwind(Box::new(Cancelled::PropagatedPanic)));
    assert!(matches!(propagated, Run::Panicked(_)));
}
