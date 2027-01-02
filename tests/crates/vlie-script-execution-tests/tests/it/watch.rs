// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::sync_channel,
};
use std::time::{Duration, Instant};

use vlie_script_execution::{cancellable, watch::watched};

#[test]
fn watcher_runs_while_work_is_live_and_joins_when_work_returns() {
    let (observed, next) = sync_channel(2);
    let done = AtomicBool::new(false);
    let answer = watched(
        || {
            let _ = observed.try_send(());
            assert!(!done.load(Ordering::Acquire));
        },
        || {
            next.recv_timeout(Duration::from_secs(5)).unwrap();
            next.recv_timeout(Duration::from_secs(5)).unwrap();
            42
        },
    )
    .unwrap();
    done.store(true, Ordering::Release);
    assert_eq!(answer, 42);
}

#[test]
fn watcher_joins_after_work_unwinds_and_preserves_the_panic() {
    let (sender, receiver) = sync_channel(1);
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        watched(
            || {
                let _ = sender.try_send(());
            },
            || {
                receiver.recv_timeout(Duration::from_secs(5)).unwrap();
                panic!("work interrupted");
            },
        )
    }));
    assert_eq!(
        *answer.unwrap_err().downcast::<&str>().unwrap(),
        "work interrupted"
    );
}

#[test]
fn cancellable_provides_a_live_handle_and_observes_cancellation() {
    let requested = AtomicBool::new(false);
    assert_eq!(
        cancellable(&requested, |call| {
            assert!(!call.is_cancelled());
            12
        })
        .unwrap(),
        12
    );
    cancellable(&requested, |call| {
        requested.store(true, Ordering::Release);
        let start = Instant::now();
        while !call.is_cancelled() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "watch did not observe cancellation"
            );
            std::thread::yield_now();
        }
    })
    .unwrap();
}
