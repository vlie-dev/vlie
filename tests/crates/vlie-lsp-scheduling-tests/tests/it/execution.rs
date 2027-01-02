// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::any::Any;
use std::sync::{Arc, mpsc};

use async_lsp::{ErrorCode, ResponseError};
use vlie_lsp_scheduling::execution::{Run, analysis_scheduler, submit, unwound};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::Cancelled;

/// Work on an admitted snapshot hands its outcome on as it is.
#[tokio::test]
async fn submitted_work_ends_as_its_run_ended() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let done = submit(&scheduler, Lane::Interactive, || Run::Done(3)).await;
    assert!(matches!(done, Run::Done(3)));
    let cancelled = submit::<()>(&scheduler, Lane::Interactive, || Run::Cancelled).await;
    assert!(matches!(cancelled, Run::Cancelled));
    let propagated = submit::<()>(&scheduler, Lane::Interactive, || Run::Propagated).await;
    assert!(matches!(propagated, Run::Propagated));
    let failed = submit::<()>(&scheduler, Lane::Interactive, || {
        Run::Failed(ResponseError::new(ErrorCode::REQUEST_FAILED, "no index"))
    })
    .await;
    assert!(matches!(failed, Run::Failed(error) if error.code == ErrorCode::REQUEST_FAILED));
}

/// REQ-1300: the work runs in the lane it was admitted to, which decides
/// whether it may wait behind other work.
#[tokio::test]
async fn submitted_work_runs_in_its_lane() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    for lane in [Lane::Interactive, Lane::Background, Lane::Batch] {
        let ran = submit(&scheduler, lane, || {
            Run::Done(Scheduler::current().map(|(_, lane)| lane))
        });
        assert!(
            matches!(ran.await, Run::Done(Some(found)) if found == lane),
            "{lane:?}"
        );
    }
}

/// The work starts when it is submitted and not when its future is polled,
/// so a main loop that is busy with a write never holds it up.
#[test]
fn submitted_work_starts_unpolled_and_outlives_its_future() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let (sender, ran) = mpsc::channel();
    drop(submit(&scheduler, Lane::Interactive, move || {
        Run::Done(sender.send(()))
    }));
    assert_eq!(ran.recv(), Ok(()));
}

/// A panic that escapes the work's own classification ends its run and not
/// its worker, so more panics than workers leave the pool serving.
#[tokio::test]
async fn a_panic_in_the_work_ends_the_run_and_not_the_worker() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    for panic in 0..=scheduler.threads() {
        let ended = submit::<()>(&scheduler, Lane::Interactive, move || {
            std::panic::resume_unwind(Box::new(format!("panic {panic}")))
        });
        let expected = format!("panic {panic}");
        assert!(matches!(ended.await, Run::Panicked(message) if message == expected));
    }
    let next = submit(&scheduler, Lane::Interactive, || Run::Done(1));
    assert!(matches!(next.await, Run::Done(1)));
}

/// REQ-8309: a propagated panic is a cancellation only when a write
/// cancelled the revision, which the run can tell while it holds it.
#[test]
fn a_propagated_panic_is_classified_by_the_revision() {
    let payload: Box<dyn Any + Send> = Box::new(Cancelled::PropagatedPanic);
    let by_a_write = unwound::<()>(&*payload, || true);
    assert!(matches!(by_a_write, Run::Cancelled));
    let by_a_panic = unwound::<()>(&*payload, || false);
    assert!(matches!(by_a_panic, Run::Propagated));
}

/// Every other unwind says itself what it was, so the revision isn't asked,
/// which for resuming work waits on the main loop.
#[test]
fn a_cancellation_or_a_panic_is_classified_without_the_revision() {
    let classified = |payload: Box<dyn Any + Send>| {
        unwound::<()>(&*payload, || panic!("the revision was asked"))
    };
    for cancelled in [Cancelled::PendingWrite, Cancelled::Local] {
        let shown = format!("{cancelled:?}");
        let run = classified(Box::new(cancelled));
        assert!(matches!(run, Run::Cancelled), "{shown}");
    }
    let borrowed = classified(Box::new("boom"));
    assert!(matches!(borrowed, Run::Panicked(message) if message == "boom"));
    let owned = classified(Box::new("bang".to_owned()));
    assert!(matches!(owned, Run::Panicked(message) if message == "bang"));
    let wordless = classified(Box::new(7));
    assert!(matches!(wordless, Run::Panicked(_)));
}

/// Whether both handles are one scheduler, which shares its permits.
fn same(first: &Scheduler, second: &Scheduler) -> bool {
    Arc::ptr_eq(&first.background().0, &second.background().0)
}

/// REQ-1300: work of a served session runs on the scheduler its main loop is
/// bound to, and work of a router without one shares a single pool with
/// every other such router.
#[test]
fn work_runs_on_the_bound_scheduler_or_the_shared_direct_one() {
    let direct = analysis_scheduler().unwrap();
    let bound = Scheduler::new(1, 1).unwrap();
    {
        let _entered = bound.enter(Lane::Background);
        assert!(same(&analysis_scheduler().unwrap(), &bound));
    }
    let again = analysis_scheduler().unwrap();
    assert!(same(&again, &direct));
    assert!(!same(&again, &bound));
}

#[test]
fn unwound_distinguishes_all_panic_payload_shapes_cancellations_and_propagated_states() {
    struct OpaquePayload;

    let mut checks = 0_usize;

    let from_str: Box<dyn Any + Send> = Box::new("static str failure");
    let str_out = unwound::<i32>(&*from_str, || {
        checks += 1;
        true
    });
    assert!(matches!(str_out, Run::Panicked(msg) if msg == "static str failure"));
    assert_eq!(checks, 0);

    let from_string: Box<dyn Any + Send> = Box::new(String::from("owned string failure"));
    let string_out = unwound::<i32>(&*from_string, || {
        checks += 1;
        true
    });
    assert!(matches!(string_out, Run::Panicked(msg) if msg == "owned string failure"));
    assert_eq!(checks, 0);

    let from_opaque: Box<dyn Any + Send> = Box::new(OpaquePayload);
    let opaque_out = unwound::<i32>(&*from_opaque, || {
        checks += 1;
        true
    });
    assert!(matches!(opaque_out, Run::Panicked(msg) if msg == "unknown panic"));
    assert_eq!(checks, 0);

    for cancel_variant in [Cancelled::PendingWrite, Cancelled::Local] {
        let payload: Box<dyn Any + Send> = Box::new(cancel_variant);
        assert!(matches!(
            unwound::<i32>(&*payload, || {
                checks += 1;
                false
            }),
            Run::Cancelled
        ));
        assert_eq!(checks, 0);
    }

    let propagated: Box<dyn Any + Send> = Box::new(Cancelled::PropagatedPanic);
    assert!(matches!(
        unwound::<i32>(&*propagated, || {
            checks += 1;
            true
        }),
        Run::Cancelled
    ));
    assert_eq!(checks, 1);

    assert!(matches!(
        unwound::<i32>(&*propagated, || {
            checks += 1;
            false
        }),
        Run::Propagated
    ));
    assert_eq!(checks, 2);
}

#[tokio::test]
async fn submit_delivers_outcomes_and_catches_panics_on_interactive_and_background_lanes() {
    struct CustomBoom;

    let scheduler = Scheduler::new(1, 1).unwrap();

    for lane in [Lane::Interactive, Lane::Background] {
        let done = submit(&scheduler, lane, || Run::Done("completed")).await;
        assert!(matches!(done, Run::Done("completed")), "{lane:?}");

        let cancelled = submit::<usize>(&scheduler, lane, || Run::Cancelled).await;
        assert!(matches!(cancelled, Run::Cancelled), "{lane:?}");

        let propagated = submit::<usize>(&scheduler, lane, || Run::Propagated).await;
        assert!(matches!(propagated, Run::Propagated), "{lane:?}");

        let explicit_panic =
            submit::<usize>(&scheduler, lane, || Run::Panicked("captured".to_owned())).await;
        assert!(
            matches!(explicit_panic, Run::Panicked(ref m) if m == "captured"),
            "{lane:?}"
        );

        let failed = submit::<usize>(&scheduler, lane, || {
            Run::Failed(ResponseError::new_with_data(
                ErrorCode::CONTENT_MODIFIED,
                "index aborted",
                serde_json::json!({"retry": true}),
            ))
        })
        .await;
        match failed {
            Run::Failed(err) => {
                assert_eq!(err.code, ErrorCode::CONTENT_MODIFIED);
                assert_eq!(err.message, "index aborted");
                assert_eq!(err.data, Some(serde_json::json!({"retry": true})));
            }
            _ => panic!("expected Run::Failed on {lane:?}"),
        }

        let str_panic =
            submit::<usize>(&scheduler, lane, || std::panic::panic_any("borrowed panic")).await;
        assert!(
            matches!(str_panic, Run::Panicked(ref m) if m == "borrowed panic"),
            "{lane:?}"
        );

        let string_panic = submit::<usize>(&scheduler, lane, move || {
            std::panic::panic_any(format!("owned panic on {lane:?}"))
        })
        .await;
        let expected_owned = format!("owned panic on {lane:?}");
        assert!(
            matches!(string_panic, Run::Panicked(ref m) if m == &expected_owned),
            "{lane:?}"
        );

        let opaque_panic =
            submit::<usize>(&scheduler, lane, || std::panic::panic_any(CustomBoom)).await;
        assert!(
            matches!(opaque_panic, Run::Panicked(ref m) if m == "unknown panic"),
            "{lane:?}"
        );

        // The single worker thread survives every panic and serves the next submission.
        let healthy = submit(&scheduler, lane, || Run::Done(77)).await;
        assert!(matches!(healthy, Run::Done(77)), "{lane:?}");
    }
}
