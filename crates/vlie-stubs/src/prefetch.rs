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
//! The pool is small and separate from the analysis pool on purpose. This work
//! blocks on disk; spending CPU-pool slots on threads waiting for I/O takes
//! those slots away from analysis, and blocking inside a work-stealing worker is
//! a classic way to deadlock.
//!
//! Priority is the order of the archive list. Callers put the platform archives
//! and the Kotlin stdlib first and the remaining dependencies after them in
//! their classpath order; the prefetch keeps that order, because the archives
//! an `import` names cannot be told apart from the rest without indexing them.
//!
//! A prefetch is cancellable: [`Prefetch::cancel`], and dropping the handle,
//! stop workers from claiming further archives. An archive a worker has already
//! admitted finishes, so the memo never holds a half-built index.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use parking_lot::Mutex;
use vlie_salsa::JarEntry;

/// Upper bound on prefetch threads, whatever the analysis pool is sized to.
///
/// This work is I/O-bound, so more threads than the storage will service
/// concurrently buys nothing and costs memory: each one can hold a decompressed
/// archive index mid-build.
const MAX_PREFETCH_THREADS: usize = 4;

/// The workers of a cancelled prefetch, which the next prefetch's workers
/// wait out before warming anything, so the cap on live workers holds across
/// a reload.
#[derive(Default)]
struct Retired(Mutex<Vec<JoinHandle<()>>>);

impl Retired {
    fn drain(&self) {
        // The lock is held while joining so that every waiting worker blocks
        // until the predecessors are gone. The guarded list is only handles.
        let mut handles = self.0.lock();
        for handle in handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// A prefetch running in the background.
///
/// Dropping it cancels it without waiting: workers claim no further archive,
/// finish the one in hand and exit, and the indexes they built stay in the
/// memo. [`Prefetch::join`] is for callers that want the classpath warm before
/// they proceed.
pub struct Prefetch {
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl Prefetch {
    /// Stop workers from claiming further archives. Idempotent and
    /// non-blocking; archives already admitted still finish.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Whether [`Prefetch::cancel`] has been called.
    pub fn is_cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Wait for the prefetch to finish every archive it was given, unless
    /// it was cancelled first.
    pub fn join(mut self) {
        for handle in std::mem::take(&mut self.workers) {
            let _ = handle.join();
        }
    }

    /// Cancel and hand over the workers still running.
    fn retire(mut self) -> Vec<JoinHandle<()>> {
        self.cancel();
        std::mem::take(&mut self.workers)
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
/// Order is the priority: callers put the archives every file needs — the JDK
/// image, the Kotlin stdlib — first, since a test-scope jar may never be touched
/// at all. Workers claim from a shared cursor rather than taking a fixed slice
/// each, so the front of the list is genuinely worked first instead of being
/// spread across threads that also hold the tail.
///
/// `analysis_jobs` caps the pool alongside `MAX_PREFETCH_THREADS`, so a run
/// pinned to `--jobs 1` does not quietly get four more threads.
pub fn prefetch_archives(archives: Vec<JarEntry>, analysis_jobs: usize) -> Prefetch {
    prefetch_archives_after(None, archives, analysis_jobs)
}

/// [`prefetch_archives`] replacing `previous`: it is cancelled, and the new
/// workers warm nothing until its workers have exited, so a reload never
/// leaves more than the pool's cap of workers alive at once.
pub fn prefetch_archives_after(
    previous: Option<Prefetch>,
    archives: Vec<JarEntry>,
    analysis_jobs: usize,
) -> Prefetch {
    // The result is discarded: the point is the memo it leaves behind, which
    // the demand path will find.
    start(previous, archives, analysis_jobs, |archive| {
        let _ = crate::queries::warm_archive_index(&archive.path, archive.hash, archive.release);
    })
}

fn start(
    previous: Option<Prefetch>,
    archives: Vec<JarEntry>,
    analysis_jobs: usize,
    warm: impl Fn(&JarEntry) + Send + Sync + 'static,
) -> Prefetch {
    let stop = Arc::new(AtomicBool::new(false));
    let retired = previous.map(Prefetch::retire).unwrap_or_default();
    if archives.is_empty() {
        // Nothing to warm: keep the retired workers on the handle, so the
        // next replacement still waits for them.
        return Prefetch {
            stop,
            workers: retired,
        };
    }
    let retired = Arc::new(Retired(Mutex::new(retired)));

    let archives: Arc<[JarEntry]> = archives.into();
    let cursor = Arc::new(AtomicUsize::new(0));
    let warm = Arc::new(warm);
    let workers = (0..worker_count(analysis_jobs, archives.len()))
        .filter_map(|i| {
            let (stop, retired, archives, cursor, warm) = (
                Arc::clone(&stop),
                Arc::clone(&retired),
                Arc::clone(&archives),
                Arc::clone(&cursor),
                Arc::clone(&warm),
            );
            std::thread::Builder::new()
                .name(format!("vlie-prefetch-{i}"))
                .spawn(move || {
                    retired.drain();
                    // Checked before claiming, so a cancelled prefetch burns
                    // no archive, and once more after, so an archive claimed
                    // as the flag was set is not admitted.
                    while !stop.load(Ordering::Acquire) {
                        let index = cursor.fetch_add(1, Ordering::Relaxed);
                        let Some(archive) = archives.get(index) else {
                            break;
                        };
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        warm(archive);
                    }
                })
                // A prefetch thread that will not spawn is not worth failing
                // over; the demand path still works.
                .ok()
        })
        .collect();

    Prefetch { stop, workers }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Barrier;
    use std::sync::mpsc;

    fn entry(name: &str) -> JarEntry {
        JarEntry::new(PathBuf::from(name), [0; 16])
    }

    fn entries(count: usize) -> Vec<JarEntry> {
        (0..count).map(|i| entry(&format!("a{i}.jar"))).collect()
    }

    /// What the workers did, recorded by a warm function that blocks nowhere.
    #[derive(Default)]
    struct Log {
        warmed: Mutex<Vec<PathBuf>>,
        threads: Mutex<BTreeSet<String>>,
        active: AtomicUsize,
        peak: AtomicUsize,
    }

    impl Log {
        fn record(&self, archive: &JarEntry) {
            let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            let name = std::thread::current().name().unwrap_or_default().to_owned();
            self.threads.lock().insert(name);
            self.warmed.lock().push(archive.path.clone());
        }

        fn finish(&self) {
            self.active.fetch_sub(1, Ordering::SeqCst);
        }

        fn warmed(&self) -> Vec<PathBuf> {
            self.warmed.lock().clone()
        }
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
        let prefetch = start(None, Vec::new(), 8, |_| panic!("nothing to warm"));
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
            let rendezvous = Arc::new(Barrier::new(cap));
            let (worker_log, worker_barrier) = (Arc::clone(&log), Arc::clone(&rendezvous));
            let prefetch = start(None, entries(cap * 2), jobs, move |archive| {
                worker_log.record(archive);
                worker_barrier.wait();
                worker_log.finish();
            });
            prefetch.join();

            assert_eq!(log.warmed().len(), cap * 2, "jobs {jobs}");
            assert_eq!(log.peak.load(Ordering::SeqCst), cap, "jobs {jobs}");
            let threads = log.threads.lock();
            assert_eq!(threads.len(), cap, "jobs {jobs}");
            assert!(
                threads
                    .iter()
                    .all(|name| name.starts_with("vlie-prefetch-")),
                "{threads:?}"
            );
        }
    }

    #[test]
    fn fewer_archives_than_workers_spawns_one_worker_per_archive() {
        let prefetch = start(None, entries(2), 8, |_| {});
        assert_eq!(prefetch.workers.len(), 2);
        prefetch.join();
    }

    #[test]
    fn join_drains_every_archive_in_the_given_order_with_one_worker() {
        let log = Arc::new(Log::default());
        let worker_log = Arc::clone(&log);
        start(None, entries(5), 1, move |archive| {
            worker_log.record(archive);
            worker_log.finish();
        })
        .join();
        assert_eq!(
            log.warmed(),
            entries(5).into_iter().map(|e| e.path).collect::<Vec<_>>()
        );
    }

    /// Workers held inside their first archive until the test releases them.
    struct Held {
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
        log: Arc<Log>,
        gone: mpsc::Receiver<()>,
    }

    fn hold(
        previous: Option<Prefetch>,
        archives: Vec<JarEntry>,
        workers: usize,
    ) -> (Prefetch, Held) {
        let entered = Arc::new(Barrier::new(workers + 1));
        let release = Arc::new(Barrier::new(workers + 1));
        let log = Arc::new(Log::default());
        let (sender, gone) = mpsc::channel::<()>();
        let (e, r, l) = (Arc::clone(&entered), Arc::clone(&release), Arc::clone(&log));
        let prefetch = start(previous, archives, workers, move |archive| {
            // The sender lives as long as the warm function, which lives as
            // long as any worker, so `gone` disconnects when all have exited.
            let _alive = &sender;
            l.record(archive);
            e.wait();
            r.wait();
            l.finish();
        });
        (
            prefetch,
            Held {
                entered,
                release,
                log,
                gone,
            },
        )
    }

    /// Cancelling while every worker is busy lets the admitted archives
    /// finish and claims no more.
    #[test]
    fn cancel_stops_further_claims_and_is_idempotent() {
        let (prefetch, held) = hold(None, entries(6), 2);
        held.entered.wait();
        prefetch.cancel();
        prefetch.cancel();
        held.release.wait();
        prefetch.join();
        assert_eq!(held.log.warmed().len(), 2);
    }

    /// Dropping the handle neither blocks on busy workers nor lets them start
    /// another archive.
    #[test]
    fn drop_while_workers_are_busy_cancels_without_blocking() {
        let (prefetch, held) = hold(None, entries(6), 2);
        held.entered.wait();
        // Both workers are parked in `release`; a blocking drop would hang.
        drop(prefetch);
        held.release.wait();
        assert!(held.gone.recv().is_err(), "workers exit once released");
        assert_eq!(held.log.warmed().len(), 2);
    }

    #[test]
    fn cancel_before_any_claim_warms_nothing() {
        let log = Arc::new(Log::default());
        // A predecessor that holds the new workers back deterministically.
        let (holding, held) = hold(None, entries(2), 1);
        held.entered.wait();
        let worker_log = Arc::clone(&log);
        let next = start(Some(holding), entries(4), 2, move |archive| {
            worker_log.record(archive);
            worker_log.finish();
        });
        next.cancel();
        held.release.wait();
        next.join();
        assert!(log.warmed().is_empty());
    }

    /// An empty classpath between two others does not let the third run
    /// alongside the first's workers.
    #[test]
    fn an_empty_replacement_keeps_the_cancelled_workers() {
        let (first, held) = hold(None, entries(4), 2);
        held.entered.wait();
        let empty = start(Some(first), Vec::new(), 2, |_| panic!("nothing to warm"));
        assert_eq!(empty.workers.len(), 2);

        let first_log = Arc::clone(&held.log);
        let third = start(Some(empty), entries(2), 2, move |_| {
            assert_eq!(first_log.active.load(Ordering::SeqCst), 0);
        });
        held.release.wait();
        third.join();
        assert_eq!(held.log.warmed().len(), 2);
    }

    /// A replacement warms nothing until the cancelled prefetch's workers
    /// are gone, so live workers stay within the cap across reloads.
    #[test]
    fn a_replacement_waits_for_the_cancelled_workers() {
        let (first, held) = hold(None, entries(4), 2);
        held.entered.wait();

        let log = Arc::new(Log::default());
        let worker_log = Arc::clone(&log);
        let second_log = Arc::clone(&held.log);
        let second = start(Some(first), entries(3), 2, move |archive| {
            // Warming under the replacement while the first's workers are
            // still held would show as an `active` count above the cap.
            worker_log.record(archive);
            assert!(
                second_log.active.load(Ordering::SeqCst) == 0,
                "the cancelled workers are still running"
            );
            worker_log.finish();
        });

        held.release.wait();
        second.join();
        assert_eq!(held.log.warmed().len(), 2);
        assert_eq!(log.warmed().len(), 3);
        assert!(log.peak.load(Ordering::SeqCst) <= 2);
    }
}
