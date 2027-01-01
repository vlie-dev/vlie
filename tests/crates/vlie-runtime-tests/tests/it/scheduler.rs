// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use tokio::sync::oneshot;
use vlie_runtime::scheduler::{Lane, Scheduler};

#[test]
fn entering_a_lane_isolates_a_stop_flag() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let stopped = Arc::new(std::sync::atomic::AtomicBool::new(true));
    vlie_runtime::cancellation::scoped(stopped, || {
        {
            let _entered = scheduler.enter(Lane::Background);
            assert!(!vlie_runtime::cancellation::is_scoped());
            vlie_runtime::cancellation::checkpoint();
        }
        assert!(vlie_runtime::cancellation::is_cancelled());
    });
}

#[tokio::test]
async fn saturated_lanes_leave_an_interactive_worker() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let (background, slots) = scheduler.background();
    let batch = scheduler.batch();
    let mut held = Vec::new();
    let mut entered = Vec::new();
    for (pool, count, lane) in [
        (background, slots, Lane::Background),
        (batch.clone(), batch.available_permits(), Lane::Batch),
    ] {
        for _ in 0..count {
            let permit = pool.clone().acquire_owned().await.unwrap();
            let (ready, waiting) = oneshot::channel();
            let (release, blocked) = std::sync::mpsc::channel::<()>();
            held.push(release);
            entered.push(waiting);
            drop(scheduler.submit(lane, move || {
                let _permit = permit;
                ready.send(()).unwrap();
                blocked.recv().unwrap();
            }));
        }
    }
    for waiting in entered {
        waiting.await.unwrap();
    }
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        scheduler.submit(Lane::Interactive, || 42),
    )
    .await;
    for release in held {
        release.send(()).unwrap();
    }
    assert_eq!(result.unwrap().unwrap().unwrap(), 42);
}

/// A caller that waits gets the payload the work panicked with, whatever
/// dropping it does.
#[tokio::test]
async fn a_waiting_caller_gets_the_payload_of_a_panic() {
    struct Payload(u32);
    impl Drop for Payload {
        fn drop(&mut self) {
            panic!("dropped");
        }
    }
    let scheduler = Scheduler::new(1, 1).unwrap();
    let raised = scheduler
        .submit(Lane::Interactive, || -> () {
            std::panic::panic_any(Payload(7));
        })
        .await
        .unwrap();
    let payload = raised.unwrap_err().downcast::<Payload>().unwrap();
    assert_eq!(payload.0, 7);
    let _ = std::mem::ManuallyDrop::new(payload);
}
