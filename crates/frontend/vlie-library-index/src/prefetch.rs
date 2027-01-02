// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Warming archive indexes ahead of the analysis that will demand them.
//!
//! Decoding the classpath is demand-driven, which is the right *semantic* model:
//! opening one file in an editor should not index ninety jars. But it turns a
//! predictable startup cost into unpredictable mid-analysis latency, and under a
//! pool it produces a thundering herd — every worker discovers it needs
//! `java.base` at the same moment.
//!
//! Prefetching is an optimization layered on that model, never a replacement for
//! it. **Correctness never depends on the prefetch**; it only decides whether a
//! later lookup blocks. If it has not reached an archive, the demand path builds
//! it, and if it is midway through one, the demand path waits on the same
//! `OnceLock` slot rather than starting a second build — which is exactly what
//! [`crate::queries`]'s single-flight memo is for. Without single-flight, a
//! prefetch would *cause* the duplicate work it is meant to avoid.
//!
//! A daemon session shares the analysis scheduler's background permits.
//! Standalone commands use a small I/O pool; prefetch never creates a
//! per-session worker pool when a shared scheduler is active.
//!
//! Priority is the order of the archive list. Callers put the platform archives
//! and the Kotlin stdlib first and the remaining dependencies after them in
//! their classpath order; the prefetch keeps that order, because the archives
//! an `import` names cannot be told apart from the rest without indexing them.
//!
//! A [`Prefetch`] is one bounded pool that outlives the archive list it is
//! working through. [`Prefetch::replace`] hands it another list, which the
//! running workers take over, so replacing never stacks pools. Cancelling, and
//! dropping the handle, empty the list. An archive a worker has already claimed
//! finishes, so the memo never holds a half-built index.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use parking_lot::Mutex;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::JarEntry;

use crate::LibraryCacheLease;

/// Upper bound on prefetch threads, whatever the analysis pool is sized to.
///
/// Archive indexing is I/O-bound: past a handful of concurrent readers the
/// disk, not the thread count, is the limit, and each extra thread holds an
/// archive index mid-build.
const MAX_PREFETCH_THREADS: usize = 4;

/// What the workers share: the archives left to warm and who is warming them.
#[derive(Default)]
struct State {
    queue: VecDeque<JarEntry>,
    /// How many workers may be alive under the current list.
    limit: usize,
    /// Which `vlie-prefetch-{i}` workers are alive.
    seats: [bool; MAX_PREFETCH_THREADS],
    cancelled: bool,
    /// Session lease on the shared library cache kept alive while workers are
    /// actively warming archives, dropped once the last worker exits or the
    /// pool is idle.
    library_lease: Option<LibraryCacheLease>,
}

impl State {
    fn alive(&self) -> usize {
        self.seats.iter().filter(|&&taken| taken).count()
    }

    /// The next archive, or `None` when the asking worker must exit: nothing
    /// is left, or the list in force allows fewer workers than are alive.
    fn claim(&mut self) -> Option<JarEntry> {
        if self.alive() > self.limit {
            return None;
        }
        self.queue.pop_front()
    }
}

struct Shared {
    state: Mutex<State>,
    cache_dir: Option<PathBuf>,
    warm: Box<dyn Fn(&JarEntry) + Send + Sync>,
}

/// A worker's place in the pool, given up when it exits or unwinds.
struct Seat<'a> {
    shared: &'a Shared,
    index: usize,
    taken: bool,
}

impl Seat<'_> {
    /// Leave under the lock that decided the exit, so a replacement either
    /// sees this worker gone or has its list claimed by it. Returns any
    /// library cache lease that becomes idle when this last worker exits so
    /// it can be dropped outside the mutex.
    fn vacate(&mut self, state: &mut State) -> Option<LibraryCacheLease> {
        state.seats[self.index] = false;
        self.taken = false;
        if state.alive() == 0 {
            state.library_lease.take()
        } else {
            None
        }
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        if self.taken {
            let released = {
                let mut state = self.shared.state.lock();
                state.seats[self.index] = false;
                if state.alive() == 0 {
                    state.library_lease.take()
                } else {
                    None
                }
            };
            drop(released);
        }
    }
}

fn work(shared: &Shared, index: usize) {
    let mut seat = Seat {
        shared,
        index,
        taken: true,
    };
    if let Some(dir) = &shared.cache_dir {
        let needs_lease = {
            let state = shared.state.lock();
            !state.cancelled && state.library_lease.is_none()
        };
        if needs_lease && let Ok(lease) = crate::disk_cache::open_library_store(dir) {
            let mut state = shared.state.lock();
            if !state.cancelled && state.alive() > 0 && state.library_lease.is_none() {
                state.library_lease = Some(lease);
            } else {
                drop(state);
                drop(lease);
            }
        }
    }
    loop {
        vlie_runtime::cancellation::checkpoint();
        let archive = {
            let mut state = shared.state.lock();
            let Some(archive) = state.claim() else {
                let released = seat.vacate(&mut state);
                drop(state);
                drop(released);
                return;
            };
            archive
        };
        (shared.warm)(&archive);
    }
}

/// Handle for one spawned prefetch worker task.
pub trait PrefetchWorkerHandle: Send {
    /// Whether the worker task has completed.
    fn is_finished(&mut self) -> bool;

    /// Wait until the worker task finishes.
    fn join(self: Box<Self>);
}

/// Execution port for spawning prefetch worker closures.
pub trait PrefetchExecutor: Send + Sync {
    /// Spawn a prefetch worker for `seat`, returning `None` if unavailable.
    fn spawn(
        &self,
        seat: usize,
        task: Box<dyn FnOnce() + Send>,
    ) -> Option<Box<dyn PrefetchWorkerHandle>>;
}

/// A pool warming archive indexes in the background.
///
/// Dropping it cancels it without waiting: workers claim no further archive,
/// finish the one in hand and exit, and the indexes they built stay in the
/// memo. [`Prefetch::join`] is for callers that want the classpath warm before
/// they proceed.
pub struct Prefetch {
    shared: Arc<Shared>,
    // A vacated seat is unavailable until its worker handle has finished.
    workers: Vec<(usize, Worker)>,
    executor: Option<Arc<dyn PrefetchExecutor>>,
}

enum Worker {
    Standalone(JoinHandle<()>),
    Shared {
        completion: tokio::sync::oneshot::Receiver<std::thread::Result<()>>,
        // The pool and a joining worker compete for the same admission.
        admission: Arc<Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>,
    },
    Custom(Box<dyn PrefetchWorkerHandle>),
}

impl Worker {
    fn finished(&mut self) -> bool {
        match self {
            Self::Standalone(worker) => worker.is_finished(),
            Self::Shared {
                completion: worker, ..
            } => !matches!(
                worker.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ),
            Self::Custom(worker) => worker.is_finished(),
        }
    }

    fn join(self) {
        match self {
            Self::Standalone(worker) => drop(worker.join()),
            Self::Shared {
                completion: worker, ..
            } => drop(worker.blocking_recv()),
            Self::Custom(worker) => worker.join(),
        }
    }
}

impl Default for Prefetch {
    /// An idle pool, which starts no thread until it is given archives.
    fn default() -> Self {
        // The result is discarded: the point is the memo it leaves behind,
        // which the demand path will find.
        Prefetch::with_cache(Some(crate::default_cache_dir(None)), |archive| {
            if !archive.is_in_memory() {
                let _ = crate::queries::warm_archive_index(
                    &archive.path,
                    archive.hash,
                    archive.release,
                );
            }
        })
    }
}

impl Prefetch {
    /// Number of worker handles that still reserve a seat.
    pub fn worker_handles(&self) -> usize {
        self.workers.len()
    }

    /// Number of workers currently occupying a seat.
    pub fn active_workers(&self) -> usize {
        self.shared.state.lock().alive()
    }

    /// Whether all worker handles have completed.
    pub fn workers_finished(&mut self) -> bool {
        self.workers.iter_mut().all(|(_, worker)| worker.finished())
    }

    /// An idle pool that runs `warm` on each archive, so a caller's tests can
    /// observe and stall its workers.
    pub fn with_warm(warm: impl Fn(&JarEntry) + Send + Sync + 'static) -> Self {
        Self::with_cache(None, warm)
    }

    /// An idle prefetch pool with an explicit cache directory and warm operation.
    pub fn with_cache(
        cache_dir: Option<PathBuf>,
        warm: impl Fn(&JarEntry) + Send + Sync + 'static,
    ) -> Self {
        Prefetch {
            shared: Arc::new(Shared {
                state: Mutex::default(),
                cache_dir,
                warm: Box::new(warm),
            }),
            workers: Vec::new(),
            executor: None,
        }
    }

    /// An idle prefetch pool driven by an explicit [`PrefetchExecutor`] port.
    pub fn with_executor(
        warm: impl Fn(&JarEntry) + Send + Sync + 'static,
        executor: Arc<dyn PrefetchExecutor>,
    ) -> Self {
        Prefetch {
            shared: Arc::new(Shared {
                state: Mutex::default(),
                cache_dir: None,
                warm: Box::new(warm),
            }),
            workers: Vec::new(),
            executor: Some(executor),
        }
    }

    /// Warm `archives` in the order given, in place of whatever was queued.
    ///
    /// `analysis_jobs` caps the pool alongside `MAX_PREFETCH_THREADS`, so a run
    /// pinned to `--jobs 1` does not quietly get four more threads. Workers
    /// already alive take the new list over after the archive in hand, and
    /// only the missing ones are spawned, so no more than the cap are ever
    /// alive. When the cap shrinks, the surplus exit before anyone claims from
    /// the new list. Never blocks on an archive or synchronous store open.
    pub fn replace(&mut self, archives: Vec<JarEntry>, analysis_jobs: usize) {
        // Never perform synchronous LMDB opening on the caller's thread (e.g.,
        // the LSP event loop): upgrade an already-open library store in memory
        // when present, and let background workers open on demand otherwise.
        let new_lease = if !archives.is_empty() {
            self.shared
                .cache_dir
                .as_deref()
                .and_then(crate::disk_cache::opened_library_session_lease)
        } else {
            None
        };
        let mut dropped_lease = None;
        let mut state = self.shared.state.lock();
        self.workers.retain_mut(|(index, worker)| {
            if worker.finished() {
                state.seats[*index] = false;
                false
            } else {
                true
            }
        });
        state.limit = worker_count(analysis_jobs, archives.len());
        state.cancelled = false;
        state.queue = archives.into();
        if let Some(lease) = new_lease {
            if state.library_lease.is_none() {
                state.library_lease = Some(lease);
            } else {
                dropped_lease = Some(lease);
            }
        }
        let wanted = state.limit.min(state.queue.len());
        for (index, occupied) in state.seats.iter_mut().enumerate() {
            if self.workers.len() >= wanted {
                break;
            }
            if self.workers.iter().any(|(seat, _)| *seat == index) {
                continue;
            }
            let shared = Arc::clone(&self.shared);
            // A prefetch thread that will not spawn is not worth failing the
            // run over: the demand path does the same work.
            let worker = if let Some(executor) = &self.executor {
                executor
                    .spawn(index, Box::new(move || work(&shared, index)))
                    .map(Worker::Custom)
            } else if let Some((scheduler, _)) = Scheduler::current() {
                let (pool, _) = scheduler.background();
                // Prefetch is optional. Leave the demand path to warm any
                // archive when there is no background capacity now.
                let Ok(permit) = pool.try_acquire_owned() else {
                    break;
                };
                let admission = Arc::new(Mutex::new(Some(permit)));
                let queued = Arc::clone(&admission);
                let completion = scheduler.submit(Lane::Background, move || {
                    let permit = queued.lock().take();
                    if let Some(_permit) = permit {
                        work(&shared, index);
                    }
                });
                Some(Worker::Shared {
                    completion,
                    admission,
                })
            } else {
                std::thread::Builder::new()
                    .name(format!("vlie-prefetch-{index}"))
                    .spawn(vlie_runtime::context::carry(move || work(&shared, index)))
                    .ok()
                    .map(Worker::Standalone)
            };
            if let Some(worker) = worker {
                *occupied = true;
                self.workers.push((index, worker));
            }
        }
        if state.alive() == 0 {
            let existing = state.library_lease.take();
            drop(state);
            drop(existing);
        } else {
            drop(state);
        }
        drop(dropped_lease);
    }

    /// Drop the queued archives. Idempotent and non-blocking; archives already
    /// claimed still finish.
    pub fn cancel(&self) {
        let released = {
            let mut state = self.shared.state.lock();
            state.cancelled = true;
            state.queue.clear();
            if state.alive() == 0 {
                state.library_lease.take()
            } else {
                None
            }
        };
        drop(released);
    }

    /// Whether [`Prefetch::cancel`] was called since the last list was given.
    pub fn is_cancelled(&self) -> bool {
        self.shared.state.lock().cancelled
    }

    /// Join the admitted prefetch workers. Archives without admitted workers
    /// are left to demand loading, and a stopped call abandons the queue.
    pub fn join(mut self) {
        let pool = Scheduler::current()
            .map(|(scheduler, _)| scheduler)
            .filter(Scheduler::is_worker);
        let interruptible = vlie_runtime::cancellation::is_scoped()
            || tokio::runtime::Handle::try_current().is_ok();
        loop {
            self.workers.retain_mut(|(_, worker)| !worker.finished());
            if self.workers.is_empty() {
                return;
            }
            vlie_runtime::cancellation::checkpoint();
            if let Some(pool) = &pool {
                // All pool threads may be joining. Take only our own
                // unstarted workers. Their queued closures become no-ops.
                self.workers.retain_mut(|(index, worker)| {
                    if let Worker::Shared { admission, .. } = worker {
                        let permit = admission.lock().take();
                        if let Some(_permit) = permit {
                            // Entering a lane clears the previous call.
                            // This job still belongs to the joining call.
                            let run =
                                vlie_runtime::cancellation::carry(|| work(&self.shared, *index));
                            let _entered = pool.enter(Lane::Background);
                            run();
                            return false;
                        }
                    }
                    true
                });
                if self.workers.is_empty() {
                    return;
                }
            }
            if !interruptible {
                break;
            }
            // On a runtime thread we cannot use oneshot::blocking_recv.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for (_, worker) in std::mem::take(&mut self.workers) {
            worker.join();
        }
    }
}

impl Drop for Prefetch {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The number of workers for `archives` under `analysis_jobs`.
pub fn worker_count(analysis_jobs: usize, archives: usize) -> usize {
    analysis_jobs.min(MAX_PREFETCH_THREADS).min(archives).max(1)
}

/// Start indexing `archives` in the background, in the order given.
///
/// Callers order by priority: the platform archive and the Kotlin stdlib first,
/// since essentially every file needs them, then the rest. See
/// [`Prefetch::replace`] for the cap `analysis_jobs` sets.
pub fn prefetch_archives(archives: Vec<JarEntry>, analysis_jobs: usize) -> Prefetch {
    let mut prefetch = Prefetch::default();
    prefetch.replace(archives, analysis_jobs);
    prefetch
}
