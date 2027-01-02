// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which threads give their allocator's pages back (REQ-4014).
//!
//! A process registers one purge for its lifetime, and any flush runs it, so
//! this binary holds only the tests that count its calls.

use std::thread::ThreadId;
use std::time::Duration;

use parking_lot::{Condvar, Mutex, MutexGuard};
use rustc_hash::FxHashSet;
use vlie_core::MemoBudget;
use vlie_lsp_memory::{flush_memos, purge_allocator};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::VlieDatabase;
use vlie_test_support as _;

static PURGED: Mutex<Vec<ThreadId>> = Mutex::new(Vec::new());
static CHANGED: Condvar = Condvar::new();
/// The tests of one process take turns with the purge.
static TURN: Mutex<()> = Mutex::new(());

/// Count purges from none, alone in this process.
fn counted() -> MutexGuard<'static, ()> {
    let turn = TURN.lock();
    vlie_runtime::memory::set_purge(|| {
        PURGED.lock().push(std::thread::current().id());
        CHANGED.notify_all();
    });
    PURGED.lock().clear();
    turn
}

/// The threads that purged, once `count` did.
fn purged(count: usize) -> Vec<ThreadId> {
    let mut purged = PURGED.lock();
    while purged.len() < count {
        let wait = CHANGED.wait_for(&mut purged, Duration::from_secs(30));
        assert!(!wait.timed_out(), "{} of {count} purged", purged.len());
    }
    purged.clone()
}

#[test]
fn a_flush_purges_the_thread_it_runs_on() {
    let _turn = counted();
    let restore = MemoBudget::Restore {
        threads: 2,
        scale: 1,
    };
    flush_memos(&mut VlieDatabase::new(), restore, None);
    assert_eq!(*PURGED.lock(), [std::thread::current().id()]);
}

#[test]
fn a_purge_without_workers_is_the_callers_alone() {
    let _turn = counted();
    purge_allocator();
    assert_eq!(*PURGED.lock(), [std::thread::current().id()]);
}

/// Each analysis worker has a heap of its own, which only it can collect.
#[test]
fn a_purge_reaches_the_caller_and_every_worker_once() {
    let _turn = counted();
    let scheduler = Scheduler::new(2, 1).unwrap();
    let entered = scheduler.enter(Lane::Interactive);
    purge_allocator();
    let threads = purged(1 + scheduler.threads());
    assert_eq!(threads[0], std::thread::current().id());
    let distinct: FxHashSet<_> = threads.iter().collect();
    assert_eq!(distinct.len(), 1 + scheduler.threads());
    drop(entered);
}
