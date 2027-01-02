// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write lock of one store beside hand-made peers. Each test takes the
//! lock files through handles of its own, as another process does.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use vlie_store::{Store, StoreError, StoreOptions, Table};

use crate::support::peer::{Queue, Waiter, hold, lock_file};
use crate::support::{
    LONG, events, format_dir, is_open, now_ms, payload, small, store, wait_until,
};

/// A store whose writes wait as long as a test may take.
fn patient() -> StoreOptions {
    StoreOptions {
        writer_wait: LONG,
        ..small()
    }
}

fn put(store: &Store, value: &[u8]) -> Result<(), StoreError> {
    store.write(|w| w.put_raw(Table::Stubs, b"k", value))
}

/// A record of this process, last seen at `seen_ms`.
fn seen(ticket: u64, seen_ms: u64) -> Waiter {
    Waiter {
        ticket,
        pid: std::process::id(),
        seen_ms,
    }
}

/// A record that stays fresh for the whole test. Its clock is ahead of the
/// store's, as that of a peer may be.
fn waiter(ticket: u64) -> Waiter {
    seen(ticket, now_ms() + 3_600_000)
}

/// A write that a peer holds off for the whole wait fails with the peer's
/// name, and turns the store read-only: later writes try once. The first one
/// that finds the lock free ends that.
#[test]
fn a_writer_that_gives_up_runs_read_only_until_the_lock_is_free() {
    let (dir, store) = store();
    let writer = hold(&format_dir(dir.path()), "writer.lock");
    std::fs::write(format_dir(dir.path()).join("writer.lock"), "  4242 \n").unwrap();
    let (_watch, wait) = events::observe("vlie_store::writer", "wait_ms");

    assert!(matches!(
        put(&store, b"1"),
        Err(StoreError::ReadOnly { holder }) if holder == "4242"
    ));
    assert_eq!(wait.load(Ordering::Relaxed), 50);
    assert!(store.is_read_only());
    assert!(matches!(
        put(&store, b"1"),
        Err(StoreError::ReadOnly { .. })
    ));
    assert_eq!(
        wait.load(Ordering::Relaxed),
        0,
        "a read-only store tries once"
    );
    assert_eq!(payload(&store, Table::Stubs, b"k"), None, "reads go on");

    drop(writer);
    put(&store, b"2").unwrap();
    assert!(!store.is_read_only());
    let holder = std::fs::read_to_string(format_dir(dir.path()).join("writer.lock")).unwrap();
    assert_eq!(holder, std::process::id().to_string());
    put(&store, b"3").unwrap();
    assert_eq!(wait.load(Ordering::Relaxed), 50, "writes wait again");
}

#[test]
fn a_lock_file_that_names_no_one_reports_an_unknown_holder() {
    for content in [&b""[..], b" \n", b"\xff\xfe"] {
        let (dir, store) = store();
        let _writer = hold(&format_dir(dir.path()), "writer.lock");
        std::fs::write(format_dir(dir.path()).join("writer.lock"), content).unwrap();
        let error = put(&store, b"1").unwrap_err();
        assert!(
            matches!(&error, StoreError::ReadOnly { holder } if holder == "unknown"),
            "{content:?}: {error:?}"
        );
        assert!(error.to_string().contains("process unknown holds"));
    }
}

/// The wait bounds a peer's turn alone. A thread of this process waits for
/// another without a limit, and never turns the store read-only.
#[test]
fn a_thread_waits_for_another_thread_past_the_peer_bound() {
    let (_dir, store) = store();
    let (entered, writing) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            store
                .write(|_| {
                    entered.send(()).unwrap();
                    // Three times what a write waits for a peer.
                    std::thread::sleep(Duration::from_millis(150));
                    Ok(())
                })
                .unwrap();
        });
        writing.recv_timeout(LONG).unwrap();
        put(&store, b"1").unwrap();
    });
    assert!(!store.is_read_only());
}

/// A file system that refuses the lock is an error of its own: the store
/// doesn't pretend that a peer writes, and doesn't turn read-only.
#[cfg(unix)]
#[test]
fn a_lock_file_that_cannot_be_read_fails_the_write_as_an_io_error() {
    use std::os::unix::ffi::OsStrExt as _;

    let (dir, closed) = store();
    let path = format_dir(dir.path());
    drop(closed);
    // A pipe can be locked, and has no start to seek to.
    let turnstile = path.join("turnstile.lock");
    std::fs::remove_file(&turnstile).unwrap();
    let name = std::ffi::CString::new(turnstile.as_os_str().as_bytes()).unwrap();
    // SAFETY: the name is a valid string for the whole call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

    // Both the write of a store that exists and that of a new one.
    for data in ["data.mdb", "lock.mdb"] {
        let refused = small().open(dir.path());
        assert!(matches!(refused, Err(StoreError::Io(_))), "{refused:?}");
        assert!(!is_open(dir.path()));
        std::fs::remove_file(path.join(data)).unwrap();
    }

    std::fs::remove_file(&turnstile).unwrap();
    let store = small().open(dir.path()).unwrap();
    put(&store, b"1").unwrap();
    assert!(!store.is_read_only());
}

/// The holder's name is for a message only, so a write that can't record it
/// commits all the same.
#[cfg(target_os = "linux")]
#[test]
fn a_writer_that_cannot_name_itself_still_writes() {
    use std::os::unix::ffi::OsStrExt as _;

    let (dir, closed) = store();
    let path = format_dir(dir.path());
    drop(closed);
    let writer = path.join("writer.lock");
    std::fs::remove_file(&writer).unwrap();
    let name = std::ffi::CString::new(writer.as_os_str().as_bytes()).unwrap();
    // SAFETY: the name is a valid string for the whole call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

    let store = small().open(dir.path()).unwrap();
    put(&store, b"1").unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"1".to_vec()));
}

/// A writer that releases the lock and wants it again queues behind the peer
/// already waiting, and several peers write in the order they arrived.
#[test]
fn waiting_writers_take_turns_in_the_order_they_arrived() {
    let (dir, store) = store();
    let path = format_dir(dir.path());
    drop(store);
    let store = patient().open(dir.path()).unwrap();
    let queue = Queue::of(&path);
    let order = Mutex::new(Vec::new());

    std::thread::scope(|scope| {
        let writer = hold(&path, "writer.lock");
        // Two peers wait already: this test stands for both.
        let waiting = lock_file(&path, "waiters.lock");
        waiting.lock_shared().unwrap();
        queue.plant(&[waiter(5), waiter(6)], b"");

        scope.spawn(|| {
            put(&store, b"1").unwrap();
            order.lock().push("store");
        });
        queue.wait_for(3);
        let tickets: Vec<_> = queue.waiters().iter().map(|found| found.ticket).collect();
        assert_eq!(tickets, [5, 6, 7], "the store queued last");

        // The lock is free, and the store still lets both peers go first.
        drop(writer);
        for peer in ["first", "second"] {
            std::thread::sleep(Duration::from_millis(20));
            let turn = lock_file(&path, "writer.lock");
            turn.try_lock().expect("the store wrote before its turn");
            order.lock().push(peer);
            queue.plant(&queue.waiters()[1..], b"");
        }
    });
    assert_eq!(*order.lock(), ["first", "second", "store"]);
    assert_eq!(queue.waiters(), [], "the store left the queue");
}

/// A read-only store tries the lock without waiting. It doesn't cut ahead of
/// a peer that waits for the lock, even when the lock is free.
#[test]
fn a_read_only_try_respects_a_queued_writer() {
    let (dir, store) = store();
    let path = format_dir(dir.path());
    let writer = hold(&path, "writer.lock");
    assert!(put(&store, b"1").is_err());

    let waiting = lock_file(&path, "waiters.lock");
    waiting.lock_shared().unwrap();
    let queue = Queue::of(&path);
    queue.plant(&[waiter(1)], b"");
    drop(writer);
    assert!(matches!(
        put(&store, b"1"),
        Err(StoreError::ReadOnly { .. })
    ));
    assert_eq!(queue.waiters().len(), 1, "the try left the queue alone");

    queue.plant(&[], b"");
    put(&store, b"1").unwrap();
}

/// Whether a write of a read-only store gets past a queue that names what
/// `found` returns, while some peer waits.
fn passes(found: impl FnOnce() -> Waiter) -> bool {
    let (dir, store) = store();
    let path = format_dir(dir.path());
    let writer = hold(&path, "writer.lock");
    assert!(put(&store, b"1").is_err());
    let waiting = lock_file(&path, "waiters.lock");
    waiting.lock_shared().unwrap();
    let queue = Queue::of(&path);
    queue.plant(&[found()], b"");
    drop(writer);
    let passed = put(&store, b"1").is_ok();
    assert_eq!(queue.waiters().is_empty(), passed, "a passed record goes");
    passed
}

/// A record holds its place while its process lives and shows signs of life.
/// A process that exited, or was never one, and a record not refreshed for a
/// second and a half hold up nobody.
#[test]
fn a_record_of_a_dead_or_silent_waiter_holds_up_nobody() {
    assert!(!passes(|| seen(1, now_ms())), "a live waiter goes first");
    assert!(!passes(|| waiter(1)), "its clock may be ahead");
    assert!(passes(|| seen(1, now_ms() - 1_500)), "silent for too long");
    for pid in [0, u32::MAX] {
        let passed = passes(|| Waiter { pid, ..waiter(1) });
        assert!(passed, "{pid} names no process");
    }
}

/// The pid of a process that ended stays taken until its parent asks for its
/// result. Such a process waits for nothing.
#[cfg(unix)]
#[test]
fn a_record_of_a_process_that_ended_holds_up_nobody() {
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let pid = child.id();
    let record = || Waiter { pid, ..waiter(1) };
    if cfg!(target_os = "linux") {
        // The child stays unreaped here, so its pid still names it.
        wait_until("the end of the child", || {
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| stat.contains(") Z "))
        });
        assert!(passes(record), "an unreaped process waits no more");
    }
    child.wait().unwrap();
    assert!(passes(record));
}

/// Nobody holds the lock of the waiters, so every record is a leftover, even
/// one that looks fresh and names a live process. A new arrival clears them at
/// once.
#[test]
fn records_without_a_live_waiter_are_cleared_at_once() {
    let (dir, closed) = store();
    let path = format_dir(dir.path());
    drop(closed);
    let store = patient().open(dir.path()).unwrap();
    let queue = Queue::of(&path);
    queue.plant(&[waiter(1), waiter(2)], b"");
    put(&store, b"1").unwrap();
    assert_eq!(queue.waiters(), []);
}

/// A queue file cut short by a crash, or with a record that has no ticket,
/// reads as the whole records before the damage.
#[test]
fn a_damaged_queue_keeps_its_whole_records_alone() {
    let (dir, store) = store();
    let path = format_dir(dir.path());
    let queue = Queue::of(&path);
    let waiting = lock_file(&path, "waiters.lock");
    waiting.lock_shared().unwrap();

    for bytes in [&b""[..], b"1234567", &[0xff; 8], &[0; 8 + 19], &[0; 8 + 20]] {
        std::fs::write(path.join("turnstile.lock"), bytes).unwrap();
        put(&store, b"1").unwrap_or_else(|error| panic!("{bytes:?}: {error}"));
    }
    queue.plant(&[waiter(0), waiter(3)], b"cut");
    assert!(matches!(
        put(&store, b"2"),
        Err(StoreError::ReadOnly { .. })
    ));
    queue_is_whole(&queue, 3);
}

fn queue_is_whole(queue: &Queue, ticket: u64) {
    let tickets: Vec<_> = queue.waiters().iter().map(|found| found.ticket).collect();
    assert_eq!(tickets, [ticket], "the writer that gave up left");
}

/// A writer that gives up takes its record with it.
#[test]
fn a_writer_that_gives_up_leaves_the_queue() {
    let (dir, store) = store();
    let _writer = hold(&format_dir(dir.path()), "writer.lock");
    let (entered, left) = mpsc::channel();
    std::thread::scope(|scope| {
        let queue = Queue::of(&format_dir(dir.path()));
        scope.spawn(|| {
            entered.send(put(&store, b"1").is_err()).unwrap();
        });
        let mut queued = false;
        while !queued && left.try_recv().is_err() {
            queued = !queue.waiters().is_empty();
        }
        assert!(queued, "the writer never queued");
    });
    assert_eq!(Queue::of(&format_dir(dir.path())).waiters(), []);
}

/// A waiting writer shows that it lives, so no peer takes its record for a
/// leftover during a long wait, and it queues again when one did.
#[test]
fn a_waiting_writer_refreshes_its_record_and_queues_again_without_it() {
    let (dir, closed) = store();
    let path = format_dir(dir.path());
    drop(closed);
    let store = patient().open(dir.path()).unwrap();
    let writer = hold(&path, "writer.lock");
    let queue = Queue::of(&path);
    std::thread::scope(|scope| {
        scope.spawn(|| put(&store, b"1").unwrap());
        queue.wait_for(1);
        let first = queue.waiters()[0];
        assert_eq!(first.pid, std::process::id());
        wait_until("a refreshed record", || {
            queue.waiters()[0].seen_ms > first.seen_ms
        });
        assert_eq!(queue.waiters()[0].ticket, first.ticket, "it kept its place");

        queue.plant(&[], b"");
        queue.wait_for(1);
        drop(writer);
    });
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"1".to_vec()));
    assert_eq!(queue.waiters(), []);
}

/// The queue file's own lock is held for moments only. A peer that keeps it
/// costs a writer no more than its wait, and the record such a writer can't
/// remove goes stale.
#[test]
fn a_peer_that_keeps_the_queue_locked_costs_one_wait() {
    let (dir, store) = store();
    let turnstile = hold(&format_dir(dir.path()), "turnstile.lock");
    let begun = Instant::now();
    assert!(matches!(
        put(&store, b"1"),
        Err(StoreError::ReadOnly { .. })
    ));
    assert!(begun.elapsed() >= Duration::from_millis(50));
    drop(turnstile);
    put(&store, b"1").unwrap();

    // The same after the writer queued: it gives up, and its record stays.
    let writer = hold(&format_dir(dir.path()), "writer.lock");
    let queue = Queue::of(&format_dir(dir.path()));
    std::thread::scope(|scope| {
        let write = scope.spawn(|| put(&store, b"2"));
        let turnstile = lock_file(&format_dir(dir.path()), "turnstile.lock");
        let file = format_dir(dir.path()).join("turnstile.lock");
        let mut kept = false;
        while !kept && !write.is_finished() {
            if turnstile.try_lock().is_ok() {
                kept = std::fs::metadata(&file).unwrap().len() > 8;
                if !kept {
                    turnstile.unlock().unwrap();
                }
            }
        }
        assert!(kept, "the writer never queued");
        assert!(write.join().unwrap().is_err());
    });
    assert_eq!(queue.waiters().len(), 1, "it could not remove its record");
    drop(writer);
    put(&store, b"2").unwrap();
    assert_eq!(queue.waiters(), []);
}
