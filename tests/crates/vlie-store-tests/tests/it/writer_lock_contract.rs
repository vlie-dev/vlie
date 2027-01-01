// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::fs::{OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use vlie_store::lock::{LockError, WriteLocks};

/// Far longer than any step of a test takes on a loaded machine.
const LONG: Duration = Duration::from_secs(60);

/// Inspect the on-disk queue under the same file lock as a peer reader.
/// The format is an eight-byte ticket header followed by 20-byte records.
fn queue_len(dir: &Path, deadline: Instant) -> usize {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("turnstile.lock"))
        .unwrap();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {
                assert!(Instant::now() < deadline, "turnstile stayed locked");
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("locking the turnstile failed: {error}"),
        }
    }
    let size = file.metadata().unwrap().len();
    file.unlock().unwrap();
    if size == 0 {
        return 0;
    }
    assert!(
        size >= 8 && (size - 8).is_multiple_of(20),
        "invalid queue length: {size}"
    );
    ((size - 8) / 20) as usize
}

fn wait_for_queue_len(dir: &Path, expected: usize) {
    let deadline = Instant::now() + LONG;
    loop {
        let len = queue_len(dir, deadline);
        if len >= expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected {expected} queued writers, saw {len}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// REQ-8634: a writer that releases the lock and wants it again queues
/// behind the one already waiting. Two instances lock through their own
/// file handles, as two processes do.
#[test]
fn a_waiting_writer_goes_before_the_one_that_released() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (
        WriteLocks::open(dir.path()).unwrap(),
        WriteLocks::open(dir.path()).unwrap(),
    );
    let order = Mutex::new(Vec::new());
    let take = |locks: &WriteLocks, name| {
        let held = locks.acquire(LONG);
        assert!(held.is_ok(), "{name} never got the lock");
        order.lock().push(name);
    };
    let held = first.acquire(LONG);
    assert!(held.is_ok());
    std::thread::scope(|scope| {
        scope.spawn(|| take(&second, "waiting"));
        wait_for_queue_len(dir.path(), 1);
        drop(held);
        take(&first, "released");
    });
    assert_eq!(*order.lock(), ["waiting", "released"]);
}

/// REQ-8634: multiple queued writers acquire the write lock in strict FIFO
/// arrival order, even when the releasing writer immediately re-enters.
#[test]
fn queued_writers_acquire_in_fifo_order() {
    let dir = tempfile::tempdir().unwrap();
    let first = WriteLocks::open(dir.path()).unwrap();
    let second = WriteLocks::open(dir.path()).unwrap();
    let third = WriteLocks::open(dir.path()).unwrap();
    let order = Mutex::new(Vec::new());
    let take = |locks: &WriteLocks, name| {
        let held = locks.acquire(LONG);
        assert!(held.is_ok(), "{name} never got the lock");
        order.lock().push(name);
    };
    let held = first.acquire(LONG);
    assert!(held.is_ok());
    std::thread::scope(|scope| {
        scope.spawn(|| take(&second, "second"));
        wait_for_queue_len(dir.path(), 1);
        scope.spawn(|| take(&third, "third"));
        wait_for_queue_len(dir.path(), 2);
        drop(held);
        take(&first, "first-again");
    });
    assert_eq!(*order.lock(), ["second", "third", "first-again"]);
}

/// REQ-8635: orphaned queue entries left behind by a killed waiter whose
/// `waiters.lock` was released by the OS are cleared immediately.
#[test]
fn a_dead_waiter_in_the_queue_is_cleared_at_once() {
    const CHILD: &str = "VLIE_STORE_WAITING_CHILD_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let locks = WriteLocks::open(&PathBuf::from(dir)).unwrap();
        let held = locks.acquire(LONG);
        assert!(held.is_ok());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let locks = WriteLocks::open(dir.path()).unwrap();
    let held = locks.acquire(LONG).ok().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "writer_lock_contract::a_dead_waiter_in_the_queue_is_cleared_at_once",
        ])
        .env(CHILD, dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for_queue_len(dir.path(), 1);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(
        queue_len(dir.path(), Instant::now() + LONG),
        1,
        "the killed waiter left its queue record"
    );
    drop(held);
    let held = locks.acquire(Duration::ZERO);
    assert!(
        held.is_ok(),
        "orphaned queue entry blocked zero-wait acquire"
    );
    assert_eq!(queue_len(dir.path(), Instant::now() + LONG), 0);
}

/// REQ-8634: a zero-wait read-only probe does not cut ahead of a queued
/// writer once the previous holder releases `writer.lock`.
#[test]
fn a_read_only_probe_respects_a_queued_writer() {
    let dir = tempfile::tempdir().unwrap();
    let first = WriteLocks::open(dir.path()).unwrap();
    let queued = WriteLocks::open(dir.path()).unwrap();
    let probe = WriteLocks::open(dir.path()).unwrap();

    let held = first.acquire(LONG);
    assert!(held.is_ok());
    std::thread::scope(|scope| {
        let (release, permit) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let acquired = queued.acquire(LONG);
            assert!(acquired.is_ok());
            // Keep the queued writer's turn until the zero-wait probe has
            // tried, regardless of which thread the scheduler runs first.
            let _ = permit.recv();
        });
        wait_for_queue_len(dir.path(), 1);
        drop(held);
        let result = probe.acquire(Duration::ZERO);
        release.send(()).unwrap();
        assert!(matches!(result, Err(LockError::Contended)));
    });
}
