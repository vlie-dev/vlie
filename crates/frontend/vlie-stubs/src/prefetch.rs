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
}

enum Worker {
    Standalone(JoinHandle<()>),
    Shared {
        completion: tokio::sync::oneshot::Receiver<std::thread::Result<()>>,
        // The pool and a joining worker compete for the same admission.
        admission: Arc<Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>,
    },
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
        }
    }

    fn join(self) {
        match self {
            Self::Standalone(worker) => drop(worker.join()),
            Self::Shared {
                completion: worker, ..
            } => drop(worker.blocking_recv()),
        }
    }
}

impl Default for Prefetch {
    /// An idle pool, which starts no thread until it is given archives.
    fn default() -> Self {
        // The result is discarded: the point is the memo it leaves behind,
        // which the demand path will find.
        Prefetch::with_cache(Some(crate::default_cache_dir(None)), |archive| {
            let _ =
                crate::queries::warm_archive_index(&archive.path, archive.hash, archive.release);
        })
    }
}

impl Prefetch {
    /// An idle pool that runs `warm` on each archive, so a caller's tests can
    /// observe and stall its workers.
    pub fn with_warm(warm: impl Fn(&JarEntry) + Send + Sync + 'static) -> Self {
        Self::with_cache(None, warm)
    }

    fn with_cache(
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
            let worker = if let Some((scheduler, _)) = Scheduler::current() {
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
fn worker_count(analysis_jobs: usize, archives: usize) -> usize {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    fn entries(prefix: &str, count: usize) -> Vec<JarEntry> {
        (0..count)
            .map(|i| JarEntry::new(PathBuf::from(format!("{prefix}{i}.jar")), [0; 16]))
            .collect()
    }

    fn paths(prefix: &str, count: usize) -> Vec<PathBuf> {
        entries(prefix, count).into_iter().map(|e| e.path).collect()
    }

    /// What the workers did. Workers only record here; the test thread
    /// asserts, because `join` discards a worker's panic.
    #[derive(Default)]
    struct Log {
        warmed: Mutex<Vec<PathBuf>>,
        threads: Mutex<BTreeSet<String>>,
        active: AtomicUsize,
        peak: AtomicUsize,
    }

    impl Log {
        fn enter(&self, archive: &JarEntry) {
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            let name = std::thread::current().name().unwrap_or_default().to_owned();
            self.threads.lock().insert(name);
            self.warmed.lock().push(archive.path.clone());
        }

        fn leave(&self) {
            self.active.fetch_sub(1, Ordering::SeqCst);
        }

        fn warmed(&self) -> Vec<PathBuf> {
            self.warmed.lock().clone()
        }
    }

    /// A pool whose warm calls park until the test lets one through.
    fn gated() -> (Prefetch, Arc<Log>, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let log = Arc::new(Log::default());
        let (entered, entries) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let worker_log = Arc::clone(&log);
        let prefetch = Prefetch::with_warm(move |archive| {
            worker_log.enter(archive);
            let _ = entered.send(());
            // A closed gate lets everything through.
            let _ = gate.lock().recv();
            worker_log.leave();
        });
        (prefetch, log, entries, release)
    }

    fn alive(prefetch: &Prefetch) -> usize {
        prefetch.shared.state.lock().alive()
    }

    fn wait_for_exit(prefetch: &mut Prefetch) {
        while prefetch
            .workers
            .iter_mut()
            .any(|(_, worker)| !worker.finished())
        {
            std::thread::yield_now();
        }
    }

    /// REQ-3121: a session uses available background admission on the
    /// shared scheduler and never creates auxiliary prefetch threads.
    #[test]
    fn shared_prefetch_uses_only_admitted_workers() {
        let scheduler = Scheduler::new(4, 3).unwrap();
        let _entered = scheduler.enter(Lane::Interactive);
        let (pool, _) = scheduler.background();
        let held = pool.clone().try_acquire_many_owned(2).unwrap();
        let log = Arc::new(Log::default());
        let worker_log = log.clone();
        let mut prefetch = Prefetch::with_warm(move |archive| {
            worker_log.enter(archive);
            worker_log.leave();
        });
        prefetch.replace(entries("a", 5), 4);
        prefetch.join();
        assert_eq!(log.warmed(), paths("a", 5));
        assert_eq!(log.peak.load(Ordering::SeqCst), 1);
        assert!(
            log.threads
                .lock()
                .iter()
                .all(|name| name.starts_with("vlie-analysis-"))
        );
        let last = pool.try_acquire_owned().unwrap();
        let mut prefetch = Prefetch::with_warm(|_| panic!("no background permit"));
        prefetch.replace(entries("b", 5), 4);
        assert!(prefetch.workers.is_empty());
        prefetch.join();
        drop((held, last));
    }

    #[test]
    fn replacement_does_not_stack_workers_that_have_vacated_but_not_exited() {
        let log = Arc::new(Log::default());
        let worker_log = log.clone();
        let mut prefetch = Prefetch::with_warm(move |archive| {
            worker_log.enter(archive);
            worker_log.leave();
        });
        // A shared worker vacated its seat under the state lock but has
        // not sent its completion yet. Its handle still occupies a slot.
        let (finished, pending) = tokio::sync::oneshot::channel();
        prefetch.workers.push((
            0,
            Worker::Shared {
                completion: pending,
                admission: Arc::default(),
            },
        ));
        prefetch.replace(entries("a", 1), 1);
        assert_eq!(prefetch.workers.len(), 1);
        assert!(log.warmed().is_empty());

        // Raising the cap can fill the next seat even though the
        // first worker's handle still reserves seat zero.
        prefetch.replace(entries("extra", 2), 2);
        assert_eq!(prefetch.workers.len(), 2);
        let (seat, extra) = prefetch.workers.pop().unwrap();
        assert_eq!(seat, 1);
        extra.join();
        assert_eq!(log.warmed(), paths("extra", 2));
        assert_eq!(alive(&prefetch), 0);

        finished.send(Ok(())).unwrap();
        prefetch.replace(entries("b", 1), 1);
        prefetch.join();
        assert_eq!(log.warmed(), [paths("extra", 2), paths("b", 1)].concat());
    }

    #[test]
    fn a_scheduler_worker_can_join_when_its_other_workers_are_occupied() {
        let scheduler = Scheduler::new(1, 1).unwrap();
        let entered = Arc::new(Barrier::new(scheduler.threads()));
        let mut releases = Vec::new();
        let mut parked = Vec::new();
        for _ in 1..scheduler.threads() {
            let (release, gate) = mpsc::channel::<()>();
            releases.push(release);
            let entered = entered.clone();
            parked.push(scheduler.submit(Lane::Interactive, move || {
                entered.wait();
                gate.recv().unwrap();
            }));
        }
        entered.wait();
        let (warm, warmed) = mpsc::channel();
        let other = scheduler.clone();
        let joiner = scheduler.submit(Lane::Batch, move || {
            let unrelated = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let ran = unrelated.clone();
            let _queued =
                other.submit(Lane::Interactive, move || ran.store(true, Ordering::SeqCst));
            let seen = unrelated.clone();
            let mut prefetch = Prefetch::with_warm(move |_| {
                assert!(
                    !seen.load(Ordering::SeqCst),
                    "join ran unrelated session work"
                );
            });
            prefetch.replace(entries("a", 1), 1);
            prefetch.join();

            // Entering the background lane must preserve the stop flag
            // of the finite call that took over this prefetch.
            let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = stopped.clone();
            let mut prefetch = Prefetch::with_warm(move |_| {
                assert!(
                    !flag.swap(true, Ordering::SeqCst),
                    "claimed a second archive after stop"
                );
            });
            prefetch.replace(entries("b", 2), 1);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                vlie_runtime::cancellation::scoped(stopped, || prefetch.join());
            }));
            let payload = result.expect_err("the join must observe the stop flag");
            assert!(vlie_runtime::cancellation::is_checkpoint(payload.as_ref()));
            warm.send(unrelated.load(Ordering::SeqCst)).unwrap();
        });
        // Release the other workers even on failure, so this test diagnoses
        // starvation without leaving the old implementation deadlocked.
        let unrelated_first = warmed.recv_timeout(std::time::Duration::from_secs(2));
        for release in releases {
            release.send(()).unwrap();
        }
        for worker in parked {
            worker.blocking_recv().unwrap().unwrap();
        }
        joiner.blocking_recv().unwrap().unwrap();
        assert!(
            !unrelated_first.expect("the joiner starved its admitted prefetch"),
            "join ran unrelated session work"
        );
    }

    #[tokio::test]
    async fn joining_shared_prefetch_in_runtime_context_does_not_panic() {
        let scheduler = Scheduler::new(1, 1).unwrap();
        let _entered = scheduler.enter(Lane::Interactive);
        let log = Arc::new(Log::default());
        let worker_log = log.clone();
        let mut prefetch = Prefetch::with_warm(move |archive| {
            worker_log.enter(archive);
            worker_log.leave();
        });
        prefetch.replace(entries("a", 2), 1);
        prefetch.join();
        assert_eq!(log.warmed(), paths("a", 2));
    }

    /// REQ-3121: the pool is `min(4, jobs, archives)` threads, never zero.
    #[test]
    fn worker_count_is_capped_by_jobs_archives_and_four() {
        for (jobs, archives, expected) in [
            (1, 10, 1),
            (2, 10, 2),
            (4, 10, 4),
            (8, 10, 4),
            (8, 2, 2),
            (0, 3, 1),
            (8, 0, 1),
        ] {
            assert_eq!(worker_count(jobs, archives), expected, "{jobs}/{archives}");
        }
    }

    #[test]
    fn an_empty_classpath_starts_no_workers() {
        let prefetch = prefetch_archives(Vec::new(), 8);
        assert!(prefetch.workers.is_empty());
        prefetch.join();
    }

    /// REQ-3121: observed concurrency reaches `min(4, jobs)` and never
    /// exceeds it, on `vlie-prefetch-{i}` threads.
    #[test]
    fn workers_never_exceed_the_cap_and_are_named() {
        for (jobs, cap) in [(1, 1), (2, 2), (4, 4), (8, 4)] {
            let log = Arc::new(Log::default());
            // The barrier only opens once `cap` workers are inside at once,
            // which proves the pool really reaches its cap.
            let rendezvous = Barrier::new(cap);
            let worker_log = Arc::clone(&log);
            let mut prefetch = Prefetch::with_warm(move |archive| {
                worker_log.enter(archive);
                rendezvous.wait();
                worker_log.leave();
            });
            prefetch.replace(entries("a", cap * 2), jobs);
            prefetch.join();

            assert_eq!(log.warmed().len(), cap * 2, "jobs {jobs}");
            assert_eq!(log.peak.load(Ordering::SeqCst), cap, "jobs {jobs}");
            let expected: BTreeSet<String> =
                (0..cap).map(|i| format!("vlie-prefetch-{i}")).collect();
            assert_eq!(*log.threads.lock(), expected, "jobs {jobs}");
        }
    }

    #[test]
    fn join_drains_every_archive_in_the_given_order_with_one_worker() {
        let (mut prefetch, log, _entries, release) = gated();
        drop(release);
        prefetch.replace(entries("a", 5), 1);
        prefetch.join();
        assert_eq!(log.warmed(), paths("a", 5));
    }

    /// Cancelling while every worker is busy lets the claimed archives
    /// finish and claims no more.
    #[test]
    fn cancel_stops_further_claims_and_is_idempotent() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 6), 2);
        entered.recv().unwrap();
        entered.recv().unwrap();
        prefetch.cancel();
        prefetch.cancel();
        assert!(prefetch.is_cancelled());
        drop(release);
        prefetch.join();
        assert_eq!(log.warmed().len(), 2);
    }

    #[test]
    fn a_stopped_join_abandons_its_unclaimed_queue() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 3), 1);
        entered.recv().unwrap();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            vlie_runtime::cancellation::scoped(stopped, || prefetch.join());
        }));
        let payload = result.expect_err("the join must observe the stop flag");
        assert!(vlie_runtime::cancellation::is_checkpoint(payload.as_ref()));
        drop(release);
        assert!(entered.recv().is_err());
        assert_eq!(log.warmed(), paths("a", 1));
    }

    /// Dropping the handle neither blocks on busy workers nor lets them start
    /// another archive.
    #[test]
    fn drop_while_workers_are_busy_cancels_without_blocking() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 6), 2);
        entered.recv().unwrap();
        entered.recv().unwrap();
        // Both workers are parked; a blocking drop would hang.
        drop(prefetch);
        drop(release);
        // The warm function, and `entered` with it, goes with the last worker.
        assert!(entered.recv().is_err(), "workers exit once released");
        assert_eq!(log.warmed().len(), 2);
    }

    /// REQ-3121: however often the list is replaced while every worker is
    /// busy, no thread is added, and the old list is not resumed.
    #[test]
    fn replacing_reuses_the_workers_and_abandons_the_old_list() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 6), 2);
        entered.recv().unwrap();
        entered.recv().unwrap();
        for list in ["b", "c", "d"] {
            prefetch.replace(entries(list, 3), 2);
            assert_eq!(prefetch.workers.len(), 2);
            assert_eq!(alive(&prefetch), 2);
        }
        drop(release);
        prefetch.join();

        let mut warmed = log.warmed().split_off(2);
        warmed.sort();
        assert_eq!(warmed, paths("d", 3));
        assert_eq!(log.peak.load(Ordering::SeqCst), 2);
        assert_eq!(log.threads.lock().len(), 2);
    }

    /// A smaller job count retires the surplus before the new list is
    /// claimed, so the new list is warmed one archive at a time.
    #[test]
    fn a_smaller_cap_retires_the_surplus_workers_first() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 8), 4);
        for _ in 0..4 {
            entered.recv().unwrap();
        }
        prefetch.replace(entries("b", 3), 1);
        // Let the old archives finish one by one: three workers leave, and
        // only the last one goes on to the new list.
        for _ in 0..3 {
            release.send(()).unwrap();
        }
        release.send(()).unwrap();
        entered.recv().unwrap();
        assert_eq!(alive(&prefetch), 1);
        assert_eq!(log.active.load(Ordering::SeqCst), 1);
        drop(release);
        prefetch.join();
        assert_eq!(log.warmed().split_off(4), paths("b", 3));
    }

    /// An empty list between two others neither adds workers nor loses the
    /// pool, and an idle pool starts again when given archives.
    #[test]
    fn an_empty_replacement_keeps_the_cap() {
        let (mut prefetch, log, entered, release) = gated();
        prefetch.replace(entries("a", 4), 2);
        entered.recv().unwrap();
        entered.recv().unwrap();
        prefetch.replace(Vec::new(), 2);
        prefetch.replace(entries("b", 2), 2);
        assert_eq!(alive(&prefetch), 2);
        drop(release);
        entered.recv().unwrap();
        entered.recv().unwrap();
        wait_for_exit(&mut prefetch);
        prefetch.replace(entries("c", 1), 2);
        prefetch.join();
        assert_eq!(log.warmed().len(), 5);
        assert_eq!(log.peak.load(Ordering::SeqCst), 2);
    }

    /// A warm call that unwinds gives its seat back.
    #[test]
    fn an_unwinding_worker_frees_its_seat() {
        let log = Arc::new(Log::default());
        let worker_log = Arc::clone(&log);
        let mut prefetch = Prefetch::with_warm(move |archive| {
            if archive.path.starts_with("bad0.jar") {
                std::panic::resume_unwind(Box::new("warm failed"));
            }
            worker_log.enter(archive);
            worker_log.leave();
        });
        prefetch.replace(entries("bad", 1), 1);
        wait_for_exit(&mut prefetch);
        prefetch.replace(entries("a", 2), 1);
        prefetch.join();
        assert_eq!(log.warmed(), paths("a", 2));
    }

    #[test]
    fn prefetch_holds_library_cache_lease_while_active_and_releases_on_cancel_and_unwind() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_dir = tmp.path().to_path_buf();

        // 1. Worker opens and holds a session lease on the isolated cache while
        // active, and releases it once cancelled and exited.
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(release_rx);
        let mut prefetch = Prefetch::with_cache(Some(cache_dir.clone()), move |_| {
            let _ = entered_tx.send(());
            let _ = gate.lock().recv();
        });
        let shared = Arc::clone(&prefetch.shared);

        prefetch.replace(Vec::new(), 1);
        assert!(shared.state.lock().library_lease.is_none());
        assert!(vlie_store::Store::live_reader(&cache_dir).is_none());

        prefetch.replace(entries("warm", 4), 1);
        entered_rx.recv().unwrap();
        let live_reader = vlie_store::Store::live_reader(&cache_dir)
            .expect("active prefetch worker must hold the library store open");
        assert!(shared.state.lock().library_lease.is_some());
        let weak = Arc::downgrade(live_reader.store());
        drop(live_reader);

        prefetch.cancel();
        drop(release_tx);
        prefetch.join();
        assert!(shared.state.lock().library_lease.is_none());
        assert!(
            weak.upgrade().is_none(),
            "library store must retire once cancelled prefetch worker exits"
        );

        // 2. A worker that unwinds still drops its library cache lease.
        let (panic_entered_tx, panic_entered_rx) = mpsc::channel();
        let mut panicking = Prefetch::with_cache(Some(cache_dir.clone()), move |_| {
            let _ = panic_entered_tx.send(());
            std::panic::resume_unwind(Box::new("simulated prefetch unwind"));
        });
        let panicking_shared = Arc::clone(&panicking.shared);
        panicking.replace(entries("bad", 1), 1);
        panic_entered_rx.recv().unwrap();
        panicking.join();
        assert!(panicking_shared.state.lock().library_lease.is_none());
        assert!(
            vlie_store::Store::live_reader(&cache_dir).is_none(),
            "unwinding prefetch worker must not leak its library cache lease"
        );
    }
}
