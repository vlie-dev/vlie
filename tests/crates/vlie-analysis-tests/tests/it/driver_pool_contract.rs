// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use vlie_analysis::driver::{DriverError, Jobs, fan_out};
use vlie_analysis::{Schedule, diagnostics_for};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::TestDb;

/// The caller and its workers share the session's job budget even
/// when the daemon has more available batch permits.
#[test]
fn shared_pass_uses_exactly_the_session_jobs() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
                // Each item waits until `jobs` items run at once, so the pass
                // reaches its width, and `peak` shows any excess. The items
                // are a multiple of each width, so none waits in vain.
                let width = Barrier::new(jobs);
                let mut delivered = Vec::new();
                fan_out(
                    db.db(),
                    Jobs::pool(jobs),
                    &(0..24).collect::<Vec<_>>(),
                    {
                        let peak = peak.clone();
                        move |_, &item| {
                            // Checked once the pass is over: an item that
                            // failed here would leave the others waiting.
                            let in_batch =
                                tracing::Span::current().id().as_ref() == Some(&parent_id);
                            let free = permits.available_permits();
                            let busy = active.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(busy, Ordering::SeqCst);
                            width.wait();
                            active.fetch_sub(1, Ordering::SeqCst);
                            Ok((item, in_batch, free))
                        }
                    },
                    |_, value| delivered.push(value),
                )
                .unwrap();
                let expected: Vec<_> = (0..24).map(|item| (item, true, 8 - jobs)).collect();
                assert_eq!(delivered, expected);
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
        wait_entered.recv().unwrap();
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
                            std::thread::yield_now();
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
        held.recv().unwrap();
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
    left.recv().unwrap();
    joined.recv().unwrap();
    assert!(matches!(
        unrelated_started.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    sibling_released.store(true, std::sync::atomic::Ordering::Release);
    release_sibling.send(()).unwrap();
    assert_eq!(finished.recv().unwrap(), Err(DriverError::Cancelled));
    unrelated_started.recv().unwrap();
    drop((release_other, releases));
    pass.blocking_recv().unwrap().unwrap();
    unrelated.blocking_recv().unwrap().unwrap();
    assert_eq!(scheduler.batch().available_permits(), 2);
}

/// Both schedules enter the caller's span on the workers they start.
#[test]
fn analysis_workers_inherit_the_callers_tracing_context() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::registry::LookupSpan;

    #[derive(Default)]
    struct WorkerEvents {
        total: AtomicUsize,
        under_parent: AtomicUsize,
    }
    struct Observe(Arc<WorkerEvents>);
    impl<S: tracing::Subscriber + for<'a> LookupSpan<'a>> tracing_subscriber::Layer<S> for Observe {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == vlie_runtime::stage_spans::TARGET
                && std::thread::current()
                    .name()
                    .is_some_and(|name| name.starts_with("vlie-analysis-"))
            {
                self.0.total.fetch_add(1, Ordering::Relaxed);
                if ctx
                    .event_scope(event)
                    .is_some_and(|scope| scope.from_root().any(|span| span.name() == "batch"))
                {
                    self.0.under_parent.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    // With a single dispatcher alive, `tracing` decides whether an event is on
    // from the thread that reaches it first, which can belong to another test
    // that has none. A second one makes it ask them all.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    for schedule in [Schedule::Given, Schedule::LongestFirst] {
        let events = Arc::new(WorkerEvents::default());
        let subscriber = tracing_subscriber::registry().with(Observe(Arc::clone(&events)));
        tracing::subscriber::with_default(subscriber, || {
            let _batch = tracing::debug_span!("batch").entered();
            let mut db = TestDb::new();
            let units = [
                db.add_java("class A { int f(int x) { return x + 1; } }").0,
                db.add_kotlin("class B { fun g(x: Int): Int = x + 1 }").0,
            ];
            db.seal_workspace();
            diagnostics_for(db.db(), &units, &schedule, Jobs::pool(2)).unwrap();
        });
        let total = events.total.load(Ordering::Relaxed);
        assert!(total > 0);
        assert_eq!(events.under_parent.load(Ordering::Relaxed), total);
    }
}
