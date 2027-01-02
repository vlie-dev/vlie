// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use tokio::sync::oneshot;
use vlie_runtime::cancellation;
use vlie_runtime::context::Context;
use vlie_runtime::scheduler::{Lane, Scheduler};

/// The names of the workers that take part when as many tasks as there are
/// workers wait for one another.
async fn workers(scheduler: &Scheduler) -> BTreeSet<String> {
    let all = Arc::new(Barrier::new(scheduler.threads()));
    let tasks: Vec<_> = (0..scheduler.threads())
        .map(|_| {
            let all = all.clone();
            scheduler.submit(Lane::Interactive, move || {
                all.wait();
                let worker = std::thread::current();
                format!("{} {:?}", worker.name().unwrap(), worker.id())
            })
        })
        .collect();
    let mut names = BTreeSet::new();
    for task in tasks {
        names.insert(task.await.unwrap().unwrap());
    }
    names
}

#[test]
fn entering_a_lane_isolates_a_stop_flag() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let stopped = Arc::new(AtomicBool::new(true));
    cancellation::scoped(stopped, || {
        {
            let _entered = scheduler.enter(Lane::Background);
            assert!(!cancellation::is_scoped());
            cancellation::checkpoint();
        }
        assert!(cancellation::is_cancelled());
    });
}

#[tokio::test]
async fn saturated_lanes_leave_an_interactive_worker() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let (background, slots) = scheduler.background();
    let batch = scheduler.batch();
    let mut held = Vec::new();
    let mut entered = Vec::new();
    for (pool, count, lane) in [
        (background, slots, Lane::Background),
        (batch.clone(), batch.available_permits(), Lane::Batch),
    ] {
        for _ in 0..count {
            let permit = pool.clone().acquire_owned().await.unwrap();
            let (ready, waiting) = oneshot::channel();
            let (release, blocked) = std::sync::mpsc::channel::<()>();
            held.push(release);
            entered.push(waiting);
            drop(scheduler.submit(lane, move || {
                let _permit = permit;
                ready.send(()).unwrap();
                blocked.recv().unwrap();
            }));
        }
    }
    for waiting in entered {
        waiting.await.unwrap();
    }
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        scheduler.submit(Lane::Interactive, || 42),
    )
    .await;
    for release in held {
        release.send(()).unwrap();
    }
    assert_eq!(result.unwrap().unwrap().unwrap(), 42);
}

/// A caller that waits gets the payload the work panicked with, whatever
/// dropping it does.
#[tokio::test]
async fn a_waiting_caller_gets_the_payload_of_a_panic() {
    struct Payload(u32);
    impl Drop for Payload {
        fn drop(&mut self) {
            panic!("dropped");
        }
    }
    let scheduler = Scheduler::new(1, 1).unwrap();
    let raised = scheduler
        .submit(Lane::Interactive, || -> () {
            std::panic::panic_any(Payload(7));
        })
        .await
        .unwrap();
    let payload = raised.unwrap_err().downcast::<Payload>().unwrap();
    assert_eq!(payload.0, 7);
    let _ = std::mem::ManuallyDrop::new(payload);
}

#[tokio::test]
async fn sessions_share_fixed_workers_and_batch_admission() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let first = workers(&scheduler).await;
    for _ in 0..5 {
        let session = scheduler.clone();
        assert_eq!(first, workers(&session).await);
        let coordinator = session.batch().try_acquire_owned().unwrap();
        let workers = session.batch_workers(2).unwrap();
        assert_eq!(workers.num_permits(), 2);
        let last = scheduler.batch_workers(10).unwrap();
        assert_eq!(last.num_permits(), 1);
        assert!(session.batch_workers(1).is_none());
        drop((coordinator, workers, last));
        assert_eq!(scheduler.batch().available_permits(), 4);
    }
    assert_eq!(first.len(), scheduler.threads());
}

/// A caller that no longer waits leaves its answer to the worker, which
/// drops it. The answer, the payload of a panic in the work, and what
/// dropping either of them raises can each panic when dropped. None of
/// it must reach the pool, which would end the process.
#[tokio::test]
async fn an_unread_answer_that_panics_when_dropped_stays_in_its_worker() {
    struct Bomb;
    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("dropped unread");
        }
    }
    /// Panics with itself `.0` more times, once for each drop.
    struct Chain(u32);
    impl Drop for Chain {
        fn drop(&mut self) {
            if self.0 > 0 {
                std::panic::panic_any(Self(self.0 - 1));
            }
        }
    }
    async fn stays_in_its_worker<T: Send + 'static>(work: fn() -> T) {
        let scheduler = Scheduler::new(1, 1).unwrap();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        drop(scheduler.submit(Lane::Interactive, move || {
            blocked.recv().unwrap();
            work()
        }));
        release.send(()).unwrap();
        for _ in 0..scheduler.threads() * 4 {
            let answer = scheduler.submit(Lane::Interactive, || 42).await;
            assert_eq!(answer.unwrap().unwrap(), 42);
        }
        assert_eq!(workers(&scheduler).await.len(), scheduler.threads());
    }
    stays_in_its_worker(|| Bomb).await;
    stays_in_its_worker(|| std::panic::panic_any(Bomb)).await;
    stays_in_its_worker(|| Chain(3)).await;
    stays_in_its_worker(|| std::panic::panic_any(Chain(3))).await;
}

/// How many threads a number of jobs gets, and how many of them the two
/// limited lanes may take together.
#[test]
fn every_size_of_pool_keeps_a_worker_for_interactive_work() {
    for (jobs, asked, threads, batch, background) in [
        (0, 0, 4, 1, 1),
        (1, 1, 4, 1, 1),
        (1, 9, 4, 1, 2),
        (2, 1, 4, 2, 1),
        (2, 2, 4, 1, 2),
        (3, 1, 6, 3, 1),
        (4, 3, 8, 4, 3),
        (4, 99, 8, 1, 6),
    ] {
        let case = format!("{jobs} jobs, {asked} in the background");
        let scheduler = Scheduler::new(jobs, asked).unwrap();
        assert_eq!(scheduler.threads(), threads, "{case}");
        let (slots, count) = scheduler.background();
        assert_eq!((slots.available_permits(), count), (background, background));
        assert_eq!(scheduler.batch().available_permits(), batch, "{case}");
        assert!(batch + background < threads, "{case}");
    }
}

/// A coordinator works alone when no worker is free, and a permit can outlive
/// the request that it was taken for.
#[test]
fn batch_work_is_busy_while_a_permit_is_held() {
    let scheduler = Scheduler::new(3, 1).unwrap();
    assert!(!scheduler.batch_busy());
    assert!(scheduler.batch_workers(0).is_none());
    assert!(!scheduler.batch_busy());
    let workers = scheduler.batch_workers(2).unwrap();
    assert_eq!(workers.num_permits(), 2);
    assert!(scheduler.batch_busy());
    drop(workers);
    assert!(!scheduler.batch_busy());
}

fn lane() -> Option<Lane> {
    Scheduler::current().map(|(_, lane)| lane)
}

#[test]
fn a_lane_lasts_as_long_as_its_guard_and_nests() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    assert_eq!(lane(), None);
    let outer = scheduler.enter(Lane::Batch);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _inner = scheduler.enter(Lane::Interactive);
        assert_eq!(lane(), Some(Lane::Interactive));
        panic!("inside the inner lane");
    }));
    assert!(unwound.is_err());
    assert_eq!(lane(), Some(Lane::Batch));
    drop(outer);
    assert_eq!(lane(), None);
}

/// A session polls its future on a thread that serves others in between.
#[tokio::test]
async fn a_scoped_future_finds_its_lane_on_every_poll() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let session = async {
        let before = lane();
        tokio::task::yield_now().await;
        (before, lane())
    };
    let other = async {
        let before = lane();
        tokio::task::yield_now().await;
        (before, lane())
    };
    let (session, other) = tokio::join!(scheduler.scope(Lane::Background, session), other);
    assert_eq!(session, (Some(Lane::Background), Some(Lane::Background)));
    assert_eq!(other, (None, None));
}

/// What work sees of the caller it runs for.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    lane: Option<Lane>,
    caller: Option<u32>,
    stopped: bool,
    worker: bool,
}

fn seen() -> Seen {
    let caller = vlie_runtime::context::current().and_then(Context::get::<u32>);
    Seen {
        lane: lane(),
        caller: caller.map(|caller| *caller),
        stopped: cancellation::is_cancelled(),
        worker: std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with("vlie-analysis-")),
    }
}

/// Work runs in the lane it was admitted to and for the caller that handed it
/// over. A stop flag belongs to the caller's own steps, so work that is to end
/// with them carries it.
#[test]
fn work_on_the_pool_keeps_its_caller() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let expected = |lane, stopped| Seen {
        lane: Some(lane),
        caller: Some(7),
        stopped,
        worker: true,
    };
    let _entered = Context::new(Arc::new(7_u32)).enter();
    cancellation::scoped(Arc::new(AtomicBool::new(true)), || {
        for lane in [Lane::Interactive, Lane::Batch, Lane::Background] {
            assert_eq!(scheduler.install(lane, seen), expected(lane, false));
            let answer = scheduler.submit(lane, seen).blocking_recv();
            assert_eq!(answer.unwrap().unwrap(), expected(lane, false));
            let carried = scheduler.submit(lane, cancellation::carry(seen));
            let carried = carried.blocking_recv().unwrap().unwrap();
            assert_eq!(carried, expected(lane, true));
        }
    });
}

/// Work that waits for other work of its pool has to take part in it, or all
/// workers wait. A thread that only entered a lane, and a worker of another
/// pool, take nobody's place.
#[test]
fn a_worker_belongs_to_one_scheduler() {
    let (one, other) = (Scheduler::new(1, 1).unwrap(), Scheduler::new(1, 1).unwrap());
    let _entered = one.enter(Lane::Batch);
    let pools = || (one.is_worker(), other.is_worker());
    assert_eq!(pools(), (false, false));
    assert_eq!(one.install(Lane::Batch, pools), (true, false));
    assert_eq!(other.install(Lane::Batch, pools), (false, true));
    let session = one.clone();
    let shared = one.install(Lane::Interactive, || session.is_worker());
    assert!(shared, "the clones of a scheduler have one pool");
}

/// Installed work can borrow from its caller, who waits for it.
#[test]
fn installed_work_borrows_its_callers_state() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let mut words = vec!["a"];
    let count = scheduler.install(Lane::Batch, || {
        words.push("b");
        words.len()
    });
    assert_eq!((count, words), (2, vec!["a", "b"]));
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        scheduler.install(Lane::Batch, || panic!("the work fails"));
    }));
    assert!(unwound.is_err(), "a panic reaches the caller");
    assert_eq!(scheduler.install(Lane::Interactive, || 1), 1);
}

/// A permit that moved into the work comes back when the work is done, however
/// it ends.
#[tokio::test]
async fn a_permit_is_held_until_the_work_ends() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    for fails in [false, true] {
        let permit = scheduler.batch().acquire_owned().await.unwrap();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let answer = scheduler.submit(Lane::Batch, move || {
            let _permit = permit;
            blocked.recv().unwrap();
            assert!(!fails, "the work fails");
        });
        assert!(scheduler.batch_busy());
        assert!(scheduler.batch().try_acquire_owned().is_err());
        release.send(()).unwrap();
        assert_eq!(answer.await.unwrap().is_err(), fails);
        assert!(!scheduler.batch_busy());
    }
}

/// A worker that runs two tasks in turn keeps nothing of the first.
#[tokio::test]
async fn a_worker_forgets_the_work_before() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let entered = Context::new(Arc::new(7_u32)).enter();
    let _ = scheduler
        .submit(Lane::Background, || panic!("ends early"))
        .await;
    drop(entered);
    let clean = Arc::new(AtomicBool::new(true));
    let all = Arc::new(Barrier::new(scheduler.threads()));
    let tasks: Vec<_> = (0..scheduler.threads())
        .map(|_| {
            let (clean, all) = (clean.clone(), all.clone());
            scheduler.submit(Lane::Interactive, move || {
                all.wait();
                if seen().caller.is_some() || lane() != Some(Lane::Interactive) {
                    clean.store(false, Ordering::Relaxed);
                }
            })
        })
        .collect();
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert!(clean.load(Ordering::Relaxed));
}

/// A system that gives no more threads has no analysis pool, and says why.
#[cfg(target_os = "linux")]
#[test]
fn a_pool_that_cannot_start_is_an_error() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let error = failing(
        &[
            Fault::new(libc::SYS_clone, libc::EAGAIN),
            Fault::new(libc::SYS_clone3, libc::EAGAIN),
        ],
        || Scheduler::new(1, 1).err(),
    );
    assert!(error.is_some());
}
