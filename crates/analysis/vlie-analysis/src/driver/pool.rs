// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Analysis driver worker admission and pool selection.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;

use vlie_runtime::scheduler::{Lane, Scheduler};

use super::DriverError;

/// Capture the caller's tracing context once per parallel pass, only when
/// analysis stage tracing is enabled.
pub(super) fn worker_trace_context() -> Option<(tracing::Dispatch, tracing::Span)> {
    if tracing::enabled!(target: vlie_runtime::stage_spans::TARGET, tracing::Level::DEBUG) {
        Some((
            tracing::dispatcher::get_default(Clone::clone),
            tracing::Span::current(),
        ))
    } else {
        None
    }
}

/// Run a worker within the caller's cancellation and tracing contexts.
/// Both contexts are restored when the work finishes or unwinds.
pub(super) fn carry_worker(
    parent: Option<(tracing::Dispatch, tracing::Span)>,
    work: impl FnOnce(),
) -> impl FnOnce() {
    vlie_runtime::cancellation::carry(move || {
        let _dispatch = parent
            .as_ref()
            .map(|(dispatch, _)| tracing::dispatcher::set_default(dispatch));
        let _parent = parent.as_ref().map(|(_, span)| span.enter());
        work();
    })
}

/// A standalone driver pool. Its coordinator runs outside the pool.
pub fn analysis_pool(threads: usize) -> Option<rayon::ThreadPool> {
    let context = vlie_runtime::context::current();
    match rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .stack_size(vlie_runtime::depth::stack_size())
        .thread_name(|i| format!("vlie-analysis-{i}"))
        .start_handler(move |_| vlie_runtime::context::adopt(context.clone()))
        .build()
    {
        Ok(pool) => Some(pool),
        Err(e) => {
            tracing::warn!("falling back to serial analysis: {e}");
            None
        }
    }
}

/// Run every step of `work` on the calling thread, in step order, and give
/// `deliver` what each finished one returns.
fn run_serial<D, T>(
    db: &D,
    steps: usize,
    work: impl Fn(&D, usize) -> Option<Result<T, DriverError>>,
    mut deliver: impl FnMut(T),
) -> Result<(), DriverError> {
    for done in (0..steps).filter_map(|step| work(db, step)) {
        deliver(done?);
    }
    Ok(())
}

/// One worker's share of a pass: take the next step from `cursor` until
/// there is none, `stop` is raised or the coordinator has left. An error
/// raises `stop` before it is sent.
fn take_steps<D, T>(
    worker: &D,
    steps: usize,
    cursor: &AtomicUsize,
    stop: &AtomicBool,
    work: &impl Fn(&D, usize) -> Option<Result<T, DriverError>>,
    sender: &SyncSender<Result<T, DriverError>>,
) {
    while !stop.load(Ordering::Acquire) {
        let step = cursor.fetch_add(1, Ordering::Relaxed);
        if step >= steps {
            return;
        }
        let Some(done) = work(worker, step) else {
            continue;
        };
        if done.is_err() {
            stop.store(true, Ordering::Release);
        }
        if sender.send(done).is_err() {
            return;
        }
    }
}

/// Raises the stop flag when the coordinator leaves, however it leaves: a
/// cancellation, a finished batch, or the delivery callback unwinding.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Run every step of `work` on at most `threads` workers of a pool that
/// lives for this call, or on the calling thread when one is enough.
///
/// Each worker takes the next step from one cursor, so uneven costs keep
/// all of them busy, and works on a handle of its own. `deliver` sees each
/// result on the calling thread, in the order the steps finish. The first
/// error stops every worker at its next step and is the call's result.
pub(super) fn run_owned<D, T>(
    db: &D,
    threads: usize,
    steps: usize,
    work: impl Fn(&D, usize) -> Option<Result<T, DriverError>> + Sync,
    mut deliver: impl FnMut(T),
) -> Result<(), DriverError>
where
    D: Clone + Send,
    T: Send,
{
    let threads = threads.min(steps);
    let pool = if threads > 1 {
        analysis_pool(threads)
    } else {
        None
    };
    let Some(pool) = pool else {
        return run_serial(db, steps, work, deliver);
    };

    let handles: Vec<D> = (0..threads).map(|_| db.clone()).collect();
    let cursor = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (work, cursor, stop) = (&work, &cursor, &stop);
    let parent = worker_trace_context();
    // The coordinator stays on the caller's thread. It can borrow the
    // snapshot and need not be Send or occupy one of the pool's workers.
    pool.in_place_scope(move |scope| {
        // A full channel means the callback is behind; a worker that
        // finished a step waits for it rather than buffering results without
        // bound. Dropping the receiver, on an error or when the callback
        // unwinds, releases the senders.
        let (sender, receiver) = std::sync::mpsc::sync_channel(threads);
        for worker in handles {
            let sender = sender.clone();
            let work_on_thread = carry_worker(parent.clone(), move || {
                take_steps(&worker, steps, cursor, stop, work, &sender);
            });
            scope.spawn(move |_| work_on_thread());
        }
        drop(sender);
        let _stop = StopOnDrop(stop);
        for done in receiver {
            deliver(done?);
        }
        Ok(())
    })
}

/// A shared pass includes its coordinator in its job budget.
pub(super) struct SharedPass {
    scheduler: Scheduler,
    lane: Lane,
    workers: usize,
    _permits: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl SharedPass {
    pub(super) fn current(threads: usize) -> Option<Self> {
        let (scheduler, lane) = Scheduler::current()?;
        let permits = if lane == Lane::Batch {
            scheduler.batch_workers(threads.saturating_sub(1))
        } else {
            None
        };
        let workers = match lane {
            Lane::Batch => permits.as_ref().map_or(0, |p| p.num_permits()),
            // The LSP has already reserved permits for its cloned handles.
            Lane::Background => threads.saturating_sub(1),
            Lane::Interactive => 0,
        };
        Some(Self {
            scheduler,
            lane,
            workers,
            _permits: permits,
        })
    }

    /// The caller executes tasks too. Every submitted worker owns its handle
    /// and work, and the coordinator joins using channels, never a Rayon
    /// scope that could run a different session's job while it waits.
    pub(super) fn run<D, T>(
        self,
        db: &D,
        steps: usize,
        work: impl Fn(&D, usize) -> Option<Result<T, DriverError>> + Send + Sync + 'static,
        mut deliver: impl FnMut(T),
    ) -> Result<(), DriverError>
    where
        D: Clone + Send + 'static,
        T: Send + 'static,
    {
        if self.workers == 0 {
            return run_serial(db, steps, work, deliver);
        }
        let work = Arc::new(work);
        let cursor = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        // Drop the receiving channel before joining on early return/unwind.
        let mut joined = Joined {
            stop: stop.clone(),
            workers: Vec::new(),
        };
        let (sender, receiver) = std::sync::mpsc::sync_channel(self.workers);
        let parent = worker_trace_context();
        for _ in 0..self.workers {
            let (work, cursor, stop) = (work.clone(), cursor.clone(), stop.clone());
            let sender = sender.clone();
            let worker = db.clone();
            joined.workers.push(self.scheduler.submit(
                self.lane,
                carry_worker(parent.clone(), move || {
                    take_steps(&worker, steps, &cursor, &stop, &*work, &sender);
                }),
            ));
        }
        drop(sender);

        while !stop.load(Ordering::Acquire) {
            let step = cursor.fetch_add(1, Ordering::Relaxed);
            if step >= steps {
                break;
            }
            if let Some(done) = work(db, step) {
                deliver(done?);
            }
            while let Ok(done) = receiver.try_recv() {
                deliver(done?);
            }
        }
        for done in receiver {
            deliver(done?);
        }
        joined.finish();
        Ok(())
    }
}

#[cfg(feature = "test-utils")]
thread_local! {
    static JOIN_OBSERVER: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = std::cell::RefCell::new(None);
}

/// Observe the next cancellation join on the caller's thread.
#[cfg(feature = "test-utils")]
pub fn test_observe_join(observer: impl FnOnce() + 'static) {
    JOIN_OBSERVER.with(|slot| *slot.borrow_mut() = Some(Box::new(observer)));
}

/// Join only this call's workers, including on cancellation and unwind.
struct Joined {
    stop: Arc<AtomicBool>,
    workers: Vec<tokio::sync::oneshot::Receiver<std::thread::Result<()>>>,
}

impl Joined {
    fn finish(&mut self) {
        while let Some(worker) = self.workers.pop() {
            if let Err(payload) = worker.blocking_recv().expect("analysis worker exited") {
                std::panic::resume_unwind(payload);
            }
        }
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        #[cfg(feature = "test-utils")]
        JOIN_OBSERVER.with(|slot| {
            if let Some(observer) = slot.borrow_mut().take() {
                observer();
            }
        });
        for worker in self.workers.drain(..) {
            drop(worker.blocking_recv());
        }
    }
}
