// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use vlie_library_index::prefetch::{Prefetch, prefetch_archives, worker_count};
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

fn alive(prefetch: &Prefetch) -> usize {
    prefetch.active_workers()
}

fn wait_for_exit(prefetch: &mut Prefetch) {
    while !prefetch.workers_finished() {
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
    assert!(prefetch.worker_handles() == 0);
    prefetch.join();
    drop((held, last));
}

#[test]
fn replacement_does_not_stack_workers_that_have_vacated_but_not_exited() {
    // 1. Hold seat vacation (`active_workers() == 0`) and handle completion
    // (`worker_handles() == 1`) independently at the `PrefetchExecutor` port:
    // a vacated-but-unfinished worker must still count against the cap and
    // reserve its seat index until its handle reports finished.
    let executor = Arc::new(vlie_test_mocks::ControlledPrefetchExecutor::new());
    let log = Arc::new(Log::default());
    let worker_log = Arc::clone(&log);
    let mut prefetch = Prefetch::with_executor(
        move |archive| {
            worker_log.enter(archive);
            worker_log.leave();
        },
        Arc::clone(&executor) as Arc<dyn vlie_library_index::prefetch::PrefetchExecutor>,
    );

    prefetch.replace(entries("a", 1), 1);
    executor.wait_until_vacated(0);
    // Worker 0 has vacated its seat (`active == 0`), yet its handle is still unfinished.
    assert_eq!(alive(&prefetch), 0);
    assert_eq!(prefetch.worker_handles(), 1);
    assert_eq!(executor.spawned_seats(), vec![0]);

    // Replacing at cap 1 while handle 0 is unfinished must NOT spawn a 2nd worker.
    prefetch.replace(entries("b", 1), 1);
    assert_eq!(prefetch.worker_handles(), 1);
    assert_eq!(executor.spawned_seats(), vec![0]);

    // Raising the cap to 2 spawns seat 1 without reusing seat 0's unfinished handle.
    prefetch.replace(entries("c", 2), 2);
    assert_eq!(prefetch.worker_handles(), 2);
    assert_eq!(executor.spawned_seats(), vec![0, 1]);
    executor.wait_until_vacated(1);

    // Once handle 0 finishes, replacing at cap 1 prunes handle 0 and keeps only handle 1.
    executor.mark_finished(0);
    prefetch.replace(entries("d", 1), 1);
    assert_eq!(prefetch.worker_handles(), 1);
    assert_eq!(executor.spawned_seats(), vec![0, 1]);

    // Releasing handle 1 allows a fresh worker to drain `d`.
    executor.mark_finished(1);
    prefetch.replace(entries("d", 1), 1);
    assert_eq!(prefetch.worker_handles(), 1);
    assert_eq!(executor.spawned_seats(), vec![0, 1, 0]);
    executor.wait_until_vacated(2);
    executor.mark_finished(2);
    prefetch.join();
    let warmed = log.warmed();
    assert!(warmed.contains(&PathBuf::from("a0.jar")));
    assert!(warmed.contains(&PathBuf::from("c0.jar")));
    assert!(warmed.contains(&PathBuf::from("d0.jar")));

    // 2. Shared scheduler: a submitted worker whose closure has not started
    // reserves its seat so replacing at cap 1 does not stack a second handle,
    // while raising the cap to 2 reserves seat 1. Cancellation of this queued
    // work must leave no archives to warm and release all its permits.
    for cancel in [false, true] {
        let scheduler = Scheduler::new(1, 2).unwrap();
        let (block_entered_tx, block_entered_rx) = mpsc::channel();
        let mut releases = Vec::new();
        let mut blockers = Vec::new();
        // The scheduler has more actual workers than the requested job count.
        // Park every worker before submitting prefetch, so no old archive can
        // be claimed until after the replacement or cancellation.
        for _ in 0..scheduler.threads() {
            let (release, gate) = mpsc::channel::<()>();
            releases.push(release);
            let entered = block_entered_tx.clone();
            blockers.push(scheduler.submit(Lane::Interactive, move || {
                let _ = entered.send(());
                let _ = gate.recv();
            }));
        }
        drop(block_entered_tx);
        for _ in 0..scheduler.threads() {
            block_entered_rx.recv().unwrap();
        }
        let _entered = scheduler.enter(Lane::Interactive);
        let shared_log = Arc::new(Log::default());
        let shared_worker_log = Arc::clone(&shared_log);
        let mut shared_prefetch = Prefetch::with_warm(move |archive| {
            shared_worker_log.enter(archive);
            shared_worker_log.leave();
        });
        shared_prefetch.replace(entries("s", 1), 1);
        assert_eq!(shared_prefetch.worker_handles(), 1);
        shared_prefetch.replace(entries("t", 1), 1);
        assert_eq!(shared_prefetch.worker_handles(), 1);
        shared_prefetch.replace(entries("u", 2), 2);
        assert_eq!(shared_prefetch.worker_handles(), 2);
        let (pool, slots) = scheduler.background();
        assert_eq!(pool.available_permits(), 0);
        let expected = if cancel {
            shared_prefetch.cancel();
            assert!(shared_prefetch.is_cancelled());
            assert_eq!(shared_prefetch.worker_handles(), 2);
            Vec::new()
        } else {
            paths("u", 2)
        };
        assert!(shared_log.warmed().is_empty());
        drop(releases);
        for blocker in blockers {
            blocker.blocking_recv().unwrap().unwrap();
        }
        shared_prefetch.join();
        let mut shared_warmed = shared_log.warmed();
        shared_warmed.sort();
        assert_eq!(shared_warmed, expected, "cancel = {cancel}");
        assert_eq!(pool.available_permits(), slots);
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
    let prefetch = prefetch_archives(Vec::new(), 8);
    assert!(prefetch.worker_handles() == 0);
    prefetch.join();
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
        assert_eq!(prefetch.worker_handles(), 2);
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

/// Whether some process has the store at `dir` open. An open store shares the
/// lock that a recovery takes alone.
fn store_is_open(dir: &std::path::Path) -> bool {
    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    std::fs::File::open(dir.join(format).join("recovery.lock"))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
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

    prefetch.replace(Vec::new(), 1);
    assert!(!store_is_open(&cache_dir));

    prefetch.replace(entries("warm", 4), 1);
    entered_rx.recv().unwrap();
    assert!(
        store_is_open(&cache_dir),
        "active prefetch worker must hold the library store open"
    );
    let weak = Arc::downgrade(&vlie_store::Store::shared(&cache_dir).unwrap());

    prefetch.cancel();
    drop(release_tx);
    prefetch.join();
    assert!(
        weak.upgrade().is_none() && !store_is_open(&cache_dir),
        "library store must retire once cancelled prefetch worker exits"
    );

    // 2. A worker that unwinds still drops its library cache lease.
    let (panic_entered_tx, panic_entered_rx) = mpsc::channel();
    let mut panicking = Prefetch::with_cache(Some(cache_dir.clone()), move |_| {
        let _ = panic_entered_tx.send(());
        std::panic::resume_unwind(Box::new("simulated prefetch unwind"));
    });
    panicking.replace(entries("bad", 1), 1);
    panic_entered_rx.recv().unwrap();
    panicking.join();
    assert!(
        !store_is_open(&cache_dir),
        "unwinding prefetch worker must not leak its library cache lease"
    );
}
