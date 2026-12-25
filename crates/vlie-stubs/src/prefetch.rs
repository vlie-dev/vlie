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
use std::sync::Arc;
use std::thread::JoinHandle;

use parking_lot::Mutex;
use vlie_common::scheduler::{Lane, Scheduler};
use vlie_salsa::JarEntry;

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
    /// sees this worker gone or has its list claimed by it.
    fn vacate(&mut self, state: &mut State) {
        state.seats[self.index] = false;
        self.taken = false;
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        if self.taken {
            self.shared.state.lock().seats[self.index] = false;
        }
    }
}

fn work(shared: &Shared, index: usize) {
    let mut seat = Seat {
        shared,
        index,
        taken: true,
    };
    loop {
        let archive = {
            let mut state = shared.state.lock();
            let Some(archive) = state.claim() else {
                seat.vacate(&mut state);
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
    workers: Vec<Worker>,
}

enum Worker {
    Standalone(JoinHandle<()>),
    Shared(tokio::sync::oneshot::Receiver<std::thread::Result<()>>),
}

impl Worker {
    fn finished(&mut self) -> bool {
        match self {
            Self::Standalone(worker) => worker.is_finished(),
            Self::Shared(worker) => !matches!(
                worker.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ),
        }
    }

    fn join(self) {
        match self {
            Self::Standalone(worker) => drop(worker.join()),
            Self::Shared(worker) => drop(worker.blocking_recv()),
        }
    }
}

impl Default for Prefetch {
    /// An idle pool, which starts no thread until it is given archives.
    fn default() -> Self {
        // The result is discarded: the point is the memo it leaves behind,
        // which the demand path will find.
        Prefetch::with_warm(|archive| {
            let _ =
                crate::queries::warm_archive_index(&archive.path, archive.hash, archive.release);
        })
    }
}

impl Prefetch {
    /// An idle pool that runs `warm` on each archive, so a caller's tests can
    /// observe and stall its workers.
    pub fn with_warm(warm: impl Fn(&JarEntry) + Send + Sync + 'static) -> Self {
        Prefetch {
            shared: Arc::new(Shared {
                state: Mutex::default(),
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
    /// the new list. Never blocks on an archive.
    pub fn replace(&mut self, archives: Vec<JarEntry>, analysis_jobs: usize) {
        self.workers.retain_mut(|worker| !worker.finished());
        let mut state = self.shared.state.lock();
        state.limit = worker_count(analysis_jobs, archives.len());
        state.cancelled = false;
        state.queue = archives.into();
        let wanted = state.limit.min(state.queue.len());
        for index in 0..MAX_PREFETCH_THREADS {
            if state.alive() >= wanted {
                break;
            }
            if state.seats[index] {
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
                Some(Worker::Shared(scheduler.submit(
                    Lane::Background,
                    move || {
                        let _permit = permit;
                        work(&shared, index);
                    },
                )))
            } else {
                std::thread::Builder::new()
                    .name(format!("vlie-prefetch-{index}"))
                    .spawn(vlie_common::context::carry(move || work(&shared, index)))
                    .ok()
                    .map(Worker::Standalone)
            };
            if let Some(worker) = worker {
                state.seats[index] = true;
                self.workers.push(worker);
            }
        }
    }

    /// Drop the queued archives. Idempotent and non-blocking; archives already
    /// claimed still finish.
    pub fn cancel(&self) {
        let mut state = self.shared.state.lock();
        state.cancelled = true;
        state.queue.clear();
    }

    /// Whether [`Prefetch::cancel`] was called since the last list was given.
    pub fn is_cancelled(&self) -> bool {
        self.shared.state.lock().cancelled
    }

    /// Join the admitted prefetch workers. Archives without admitted workers
    /// are left to demand loading, and a stopped call abandons the queue.
    pub fn join(mut self) {
        while vlie_common::cancellation::is_scoped() {
            self.workers.retain_mut(|worker| !worker.finished());
            if self.workers.is_empty() {
                break;
            }
            vlie_common::cancellation::checkpoint();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for worker in std::mem::take(&mut self.workers) {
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
        while alive(&prefetch) > 0 {
            std::thread::yield_now();
        }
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
        while alive(&prefetch) > 0 {
            std::thread::yield_now();
        }
        prefetch.replace(entries("a", 2), 1);
        prefetch.join();
        assert_eq!(log.warmed(), paths("a", 2));
    }
}
