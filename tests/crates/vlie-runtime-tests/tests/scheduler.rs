// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When the scheduler's workers release memory. The purge hook is
//! process-wide, so this file holds a single test and runs as its own binary.

use vlie_test_support as _;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use vlie_runtime::scheduler::{Lane, Scheduler};

/// Run one interactive task on every analysis worker so any preceding task on
/// every worker thread has completed through the end of its closure.
async fn drain_workers(scheduler: &Scheduler) {
    let threads = scheduler.threads();
    let barrier = Arc::new(Barrier::new(threads));
    let tasks: Vec<_> = (0..threads)
        .map(|_| {
            let barrier = barrier.clone();
            scheduler.submit(Lane::Interactive, move || {
                barrier.wait();
            })
        })
        .collect();
    for task in tasks {
        task.await
            .expect("worker task channel closed before completing")
            .expect("worker barrier task panicked");
    }
}

/// Interactive work (such as a keystroke's syntax request) must not purge the
/// allocator on every call, while background and batch workers still release
/// free pages when their work finishes.
#[tokio::test]
async fn interactive_work_does_not_purge_allocator() {
    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_runtime::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    let scheduler = Scheduler::new(2, 1).expect("scheduler pool must start");
    let value = scheduler
        .submit(Lane::Interactive, || 42)
        .await
        .expect("interactive channel closed")
        .expect("interactive task panicked");
    assert_eq!(value, 42);
    drain_workers(&scheduler).await;
    assert_eq!(
        PURGES.load(Ordering::SeqCst),
        0,
        "interactive work must not purge the allocator"
    );

    let bg = scheduler
        .submit(Lane::Background, || 7)
        .await
        .expect("background channel closed")
        .expect("background task panicked");
    assert_eq!(bg, 7);
    drain_workers(&scheduler).await;
    assert_eq!(
        PURGES.load(Ordering::SeqCst),
        1,
        "background work still purges free worker pages"
    );

    let batch = scheduler
        .submit(Lane::Batch, || 9)
        .await
        .expect("batch channel closed")
        .expect("batch task panicked");
    assert_eq!(batch, 9);
    drain_workers(&scheduler).await;
    assert_eq!(
        PURGES.load(Ordering::SeqCst),
        2,
        "batch work still purges free worker pages"
    );

    // An idle sweep asks for it from a thread that belongs to no worker.
    let threads = scheduler.threads();
    scheduler.purge_workers();
    let started = std::time::Instant::now();
    while PURGES.load(Ordering::SeqCst) < 2 + threads && started.elapsed().as_secs() < 20 {
        tokio::task::yield_now().await;
    }
    drain_workers(&scheduler).await;
    assert_eq!(
        PURGES.load(Ordering::SeqCst),
        2 + threads,
        "every worker purges its own heap once"
    );
}
