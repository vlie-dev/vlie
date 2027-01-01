// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public prefetch scheduling, cancellation, and worker lifecycle.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Barrier, mpsc};
use std::sync::atomic::{AtomicUsize, Ordering};
use parking_lot::Mutex;
use vlie_library_index::Prefetch;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::JarEntry;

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
