// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared analysis workers and daemon-wide admission for long-running work.

use std::cell::RefCell;
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

/// The kind of work occupying an analysis worker.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Lane {
    /// User-facing queries, which need no permit.
    Interactive,
    /// Workspace-wide command analysis.
    Batch,
    /// Indexing, diagnostic delivery and maintenance.
    Background,
}

/// One fixed pool of analysis threads, with independent admission budgets
/// whose sum leaves capacity for interactive work.
#[derive(Clone)]
pub struct Scheduler(Arc<Shared>);

struct Shared {
    pool: rayon::ThreadPool,
    batch: Arc<Semaphore>,
    batch_slots: usize,
    background: Arc<Semaphore>,
    background_slots: usize,
}

thread_local! {
    static CURRENT: RefCell<Option<(Scheduler, Lane)>> = const { RefCell::new(None) };
}

/// Restores the enclosing scheduler and lane when work ends or unwinds.
pub struct Entered {
    previous: Option<(Scheduler, Lane)>,
    _call: crate::cancellation::Restore,
}

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.previous.take());
    }
}

impl Scheduler {
    /// Builds the process's analysis pool. The background cap also bounds
    /// the live database snapshots held by background LSP work.
    ///
    /// # Errors
    /// Returns the platform error if the worker pool cannot start.
    pub fn new(jobs: usize, background_slots: usize) -> std::io::Result<Self> {
        let threads = jobs.saturating_mul(2).max(4).min(rayon::max_num_threads());
        let background_slots = background_slots.clamp(1, threads - 2);
        let batch_slots = jobs.max(1).min(threads - background_slots - 1);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .stack_size(crate::depth::stack_size())
            .thread_name(|index| format!("vlie-analysis-{index}"))
            .build()
            .map_err(std::io::Error::other)?;
        Ok(Self(Arc::new(Shared {
            pool,
            batch: Arc::new(Semaphore::new(batch_slots)),
            batch_slots,
            background: Arc::new(Semaphore::new(background_slots)),
            background_slots,
        })))
    }

    /// Total analysis threads, independent of the number of callers.
    pub fn threads(&self) -> usize {
        self.0.pool.current_num_threads()
    }

    /// Background permits shared by every session, including their workers.
    pub fn background(&self) -> (Arc<Semaphore>, usize) {
        (self.0.background.clone(), self.0.background_slots)
    }

    /// Batch admission, acquired asynchronously before submitting work.
    pub fn batch(&self) -> Arc<Semaphore> {
        self.0.batch.clone()
    }

    /// Whether admitted batch work may still hold a workspace database.
    pub fn batch_busy(&self) -> bool {
        self.0.batch.available_permits() < self.0.batch_slots
    }

    /// The scheduler and lane of the calling thread, if it serves a session.
    pub fn current() -> Option<(Self, Lane)> {
        CURRENT.with_borrow(Clone::clone)
    }

    /// Bind the scheduler to synchronous work in this lane.
    #[must_use]
    pub fn enter(&self, lane: Lane) -> Entered {
        Entered {
            previous: CURRENT.replace(Some((self.clone(), lane))),
            _call: crate::cancellation::clear(),
        }
    }

    /// Poll a session future with its scheduler bound on every poll.
    pub async fn scope<T>(&self, lane: Lane, future: impl Future<Output = T>) -> T {
        let mut future = std::pin::pin!(future);
        std::future::poll_fn(|cx| {
            let _entered = self.enter(lane);
            future.as_mut().poll(cx)
        })
        .await
    }

    /// Ask every fixed worker to purge its heap when it next becomes idle.
    pub fn purge_workers(&self) {
        self.0.pool.spawn_broadcast(|_| crate::memory::purge());
    }

    /// Claim up to `wanted` additional batch workers without waiting. The
    /// coordinator already holds one permit and can always run serially.
    pub fn batch_workers(&self, wanted: usize) -> Option<OwnedSemaphorePermit> {
        let mut permits: Option<OwnedSemaphorePermit> = None;
        for _ in 0..wanted {
            let Ok(permit) = self.0.batch.clone().try_acquire_owned() else {
                break;
            };
            match &mut permits {
                Some(permits) => permits.merge(permit),
                None => permits = Some(permit),
            }
        }
        permits
    }

    /// Execute admitted synchronous work borrowing caller-owned state.
    pub fn install<T: Send>(&self, lane: Lane, work: impl FnOnce() -> T + Send) -> T {
        self.0.pool.install(crate::context::carry(|| {
            let _entered = self.enter(lane);
            work()
        }))
    }

    /// Whether this thread belongs to this scheduler's worker pool.
    pub fn is_worker(&self) -> bool {
        self.0.pool.current_thread_index().is_some()
    }

    /// Submit admitted work, with its caller's context. The caller moves
    /// any admission permit into `work` so it lives until the work exits.
    /// An unwind is delivered to the caller instead of escaping the pool,
    /// and one from dropping an answer no one waits for ends there.
    pub fn submit<T: Send + 'static>(
        &self,
        lane: Lane,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> oneshot::Receiver<std::thread::Result<T>> {
        let (sender, receiver) = oneshot::channel();
        let scheduler = self.clone();
        self.0.pool.spawn_fifo(crate::context::carry(move || {
            let _entered = scheduler.enter(lane);
            // Work owns its captures, which are dropped even if it unwinds.
            // The scheduler reads none of that state again; the caller
            // receives the payload and owns recovery of any shared state.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            if let Err(unread) = sender.send(result) {
                discard(unread);
            }
            // Fixed workers retain their allocator heap between calls.
            // Interactive requests skip per-call purges so syntax and typing
            // answers do not pay for an allocator sweep; deferred idle-tick
            // purges after periodic edit sweeps, idle sweeps and flushes, and
            // daemon reclamation purge worker heaps instead.
            if lane != Lane::Interactive {
                crate::memory::purge();
            }
        }));
        receiver
    }
}

/// Drop an answer that no one waits for. A panic in its destructor would end
/// the process if it reached the pool, and what that panic raises can panic
/// when it is dropped in turn. A third one is not dropped, because a chain of
/// them need not end.
fn discard<T>(unread: T) {
    fn dropped<T>(value: T) -> std::thread::Result<()> {
        // The closure owns `value` only to drop it, and nothing reads what it
        // captured after an unwind.
        crate::isolation::catch(std::panic::AssertUnwindSafe(|| drop(value)))
    }
    if let Err(raised) = dropped(unread)
        && let Err(raised) = dropped(raised)
    {
        let _ = std::mem::ManuallyDrop::new(raised);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_a_lane_isolates_a_stop_flag() {
        let scheduler = Scheduler::new(1, 1).unwrap();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(true));
        crate::cancellation::scoped(stopped, || {
            {
                let _entered = scheduler.enter(Lane::Background);
                assert!(!crate::cancellation::is_scoped());
                crate::cancellation::checkpoint();
            }
            assert!(crate::cancellation::is_cancelled());
        });
    }

    #[test]
    fn sessions_share_fixed_workers_and_batch_admission() {
        let scheduler = Scheduler::new(4, 3).unwrap();
        let first = scheduler.0.pool.broadcast(|_| std::thread::current().id());
        for _ in 0..5 {
            let session = scheduler.clone();
            assert_eq!(
                first,
                session.0.pool.broadcast(|_| std::thread::current().id())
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
            scheduler.0.pool.broadcast(|_| ());
        }
        stays_in_its_worker(|| Bomb).await;
        stays_in_its_worker(|| std::panic::panic_any(Bomb)).await;
        stays_in_its_worker(|| Chain(3)).await;
        stays_in_its_worker(|| std::panic::panic_any(Chain(3))).await;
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
}
