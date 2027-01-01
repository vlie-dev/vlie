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

    /// Observe the fixed workers after every worker has processed the barrier.
    #[cfg(feature = "test-utils")]
    pub fn test_worker_ids(&self) -> Vec<std::thread::ThreadId> {
        self.0.pool.broadcast(|_| std::thread::current().id())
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
