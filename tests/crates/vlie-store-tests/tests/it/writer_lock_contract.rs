// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::{Duration, Instant};
use parking_lot::Mutex;
use vlie_store::lock::{WriteLocks, LockError, test_utils};

/// Far longer than any step of a test takes on a loaded machine.
const LONG: Duration = Duration::from_secs(60);

fn wait_for_queue_len(dir: &Path, expected: usize) {
    let deadline = Instant::now() + LONG;
    loop {
        let len = test_utils::queue_len(dir, deadline);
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
    let dir = tempfile::tempdir().unwrap();
    let locks = WriteLocks::open(dir.path()).unwrap();
    test_utils::plant_orphaned_waiter(dir.path());

    let held = locks.acquire(Duration::ZERO);
    assert!(held.is_ok(), "orphaned queue entry blocked zero-wait acquire");
    assert_eq!(test_utils::queue_len(dir.path(), Instant::now() + LONG), 0);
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
        scope.spawn(|| {
            let acquired = queued.acquire(LONG);
            assert!(acquired.is_ok());
        });
        wait_for_queue_len(dir.path(), 1);
        drop(held);
        assert!(matches!(
            probe.acquire(Duration::ZERO),
            Err(LockError::Contended)
        ));
    });
}
