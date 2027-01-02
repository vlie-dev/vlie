// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vlie_analysis::driver::{DriverError, Jobs, fan_out};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_test_mocks::TestDb;

/// The caller and its workers share the session's job budget even
/// when the daemon has more available batch permits.
#[test]
fn shared_pass_uses_exactly_the_session_jobs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let scheduler = Scheduler::new(8, 3).unwrap();
    for jobs in [2, 3] {
        let permit = scheduler.batch().try_acquire_owned().unwrap();
        let permits = scheduler.batch();
        let peak = scheduler
            .submit(Lane::Batch, move || {
                let _permit = permit;
                let _subscriber = tracing::subscriber::set_default(
                    tracing_subscriber::fmt()
                        .with_max_level(tracing::Level::DEBUG)
                        .with_writer(std::io::sink)
                        .finish(),
                );
                let _batch = tracing::debug_span!("batch").entered();
                let parent_id = tracing::Span::current()
                    .id()
                    .expect("the test batch span is enabled");
                let db = TestDb::new();
                let active = Arc::new(AtomicUsize::new(0));
                let peak = Arc::new(AtomicUsize::new(0));
                let reached = Arc::new(AtomicBool::new(false));
                let mut delivered = Vec::new();
                fan_out(
                    db.db(),
                    Jobs::pool(jobs),
                    &(0..24).collect::<Vec<_>>(),
                    {
                        let peak = peak.clone();
                        move |_, &item| {
                            assert_eq!(tracing::Span::current().id().as_ref(), Some(&parent_id));
                            assert_eq!(permits.available_permits(), 8 - jobs);
                            let busy = active.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(busy, Ordering::SeqCst);
                            if busy >= jobs {
                                reached.store(true, Ordering::Release);
                            }
                            let end = std::time::Instant::now() + Duration::from_secs(5);
                            while !reached.load(Ordering::Acquire) {
                                assert!(
                                    std::time::Instant::now() < end,
                                    "pass did not reach requested width"
                                );
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            std::thread::sleep(Duration::from_millis(10));
                            active.fetch_sub(1, Ordering::SeqCst);
                            Ok(item)
                        }
                    },
                    |_, value| delivered.push(value),
                )
                .unwrap();
                assert_eq!(delivered, (0..24).collect::<Vec<_>>());
                peak.load(Ordering::SeqCst)
            })
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(peak, jobs);
        assert_eq!(scheduler.batch().available_permits(), 8);
    }
}

/// A cancelled coordinator waits only for its own sibling, even if an
/// independent job queues while all other analysis workers are busy.
#[test]
fn shared_pass_interrupt_does_not_run_another_session() {
    use std::sync::mpsc;
    use std::time::Duration;
    use tracing_subscriber::layer::Context;
    use tracing_subscriber::prelude::*;
    use vlie_salsa::{CallCancellation, Db as _, VlieDatabase};

    struct JoinEvents(mpsc::Sender<()>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for JoinEvents {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if event.metadata().target() == "vlie_analysis::driver::pool::join" {
                let _ = self.0.send(());
            }
        }
    }

    let scheduler = Scheduler::new(2, 1).unwrap();
    let other_workers = scheduler.threads() - 2;
    let (entered, wait_entered) = mpsc::channel();
    let mut releases = Vec::new();
    for _ in 0..other_workers {
        let (release, wait) = mpsc::channel::<()>();
        releases.push(release);
        let entered = entered.clone();
        drop(scheduler.submit(Lane::Interactive, move || {
            entered.send(()).unwrap();
            let _ = wait.recv();
        }));
    }
    for _ in 0..other_workers {
        wait_entered.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    let call = Arc::new(CallCancellation::default());
    let interrupted = call.clone();
    let permit = scheduler.batch().try_acquire_owned().unwrap();
    let (holding, held) = mpsc::channel();
    let (release_sibling, sibling) = mpsc::channel::<()>();
    let sibling = Arc::new(parking_lot::Mutex::new(sibling));
    let (leaving, left) = mpsc::channel();
    let (ended, finished) = mpsc::channel();
    let (joining, joined) = mpsc::channel();
    let sibling_released = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let coordinator_id = Arc::new(parking_lot::Mutex::new(None));
    let done_for_pass = done.clone();
    let coordinator_for_pass = coordinator_id.clone();
    let pass = scheduler.submit(Lane::Batch, move || {
        let _permit = permit;
        interrupted.scoped(|| {
            let db = TestDb::new();
            let coordinator = std::thread::current().id();
            *coordinator_for_pass.lock() = Some(coordinator);
            let _subscriber = tracing::subscriber::set_default(
                tracing_subscriber::registry().with(JoinEvents(joining)),
            );
            let result = fan_out(
                db.db(),
                Jobs::pool(2),
                &[0, 1],
                move |_, _| {
                    assert!(vlie_runtime::cancellation::is_scoped());
                    holding.send(()).unwrap();
                    if std::thread::current().id() == coordinator {
                        while !vlie_runtime::cancellation::is_cancelled() {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        leaving.send(()).unwrap();
                        Err(DriverError::Cancelled)
                    } else {
                        let _ = sibling.lock().recv();
                        Err(DriverError::Cancelled)
                    }
                },
                |_, _: ()| {},
            );
            done_for_pass.store(true, std::sync::atomic::Ordering::Release);
            ended.send(result).unwrap();
        });
    });
    for _ in 0..2 {
        held.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let (unrelated_entered, unrelated_started) = mpsc::channel();
    let (release_other, other) = mpsc::channel::<()>();
    let other_permit = scheduler.background().0.try_acquire_owned().unwrap();
    let released = sibling_released.clone();
    let unrelated = scheduler.submit(Lane::Background, move || {
        assert!(
            released.load(std::sync::atomic::Ordering::Acquire),
            "unrelated work ran before the sibling was released"
        );
        if *coordinator_id.lock() == Some(std::thread::current().id()) {
            assert!(
                done.load(std::sync::atomic::Ordering::Acquire),
                "coordinator executed other work during its own join"
            );
        }
        let _permit = other_permit;
        assert!(!vlie_runtime::cancellation::is_scoped());
        assert!(!VlieDatabase::new().call_cancelled());
        vlie_runtime::cancellation::checkpoint();
        unrelated_entered.send(()).unwrap();
        let _ = other.recv();
    });
    call.cancel();
    left.recv_timeout(Duration::from_secs(5)).unwrap();
    joined.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(matches!(
        unrelated_started.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    sibling_released.store(true, std::sync::atomic::Ordering::Release);
    release_sibling.send(()).unwrap();
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(5)).unwrap(),
        Err(DriverError::Cancelled)
    );
    unrelated_started
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    drop((release_other, releases));
    pass.blocking_recv().unwrap().unwrap();
    unrelated.blocking_recv().unwrap().unwrap();
    assert_eq!(scheduler.batch().available_permits(), 2);
}
