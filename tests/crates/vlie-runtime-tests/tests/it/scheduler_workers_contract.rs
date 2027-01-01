// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::scheduler::*;

#[test]
fn sessions_share_fixed_workers_and_batch_admission() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let first = scheduler.test_worker_ids();
    for _ in 0..5 {
        let session = scheduler.clone();
        assert_eq!(
            first,
            session.test_worker_ids()
        );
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
        scheduler.test_worker_ids();
    }
    stays_in_its_worker(|| Bomb).await;
    stays_in_its_worker(|| std::panic::panic_any(Bomb)).await;
    stays_in_its_worker(|| Chain(3)).await;
    stays_in_its_worker(|| std::panic::panic_any(Chain(3))).await;
}
