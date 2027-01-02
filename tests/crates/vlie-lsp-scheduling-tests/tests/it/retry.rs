// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{pending, ready};
use std::sync::Arc;

use async_lsp::{ErrorCode, ResponseError};
use futures::poll;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use vlie_lsp_scheduling::execution::{Run, Started};
use vlie_lsp_scheduling::retry::{Rerun, with_reruns};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};

type Permit = Option<Arc<OwnedSemaphorePermit>>;

/// The revision after `writes` database writes.
fn at(writes: u64) -> SnapshotVersion {
    SnapshotVersion::new(0, 0, 0, writes)
}

fn run<T: Send + 'static>(ended: Run<T>) -> Started<T> {
    Box::pin(ready(ended))
}

fn started(ended: Run<u8>, writes: u64) -> Rerun<u8> {
    Rerun::Started {
        run: run(ended),
        version: at(writes),
    }
}

fn failure() -> ResponseError {
    ResponseError::new(ErrorCode::REQUEST_FAILED, "no index")
}

/// What a request answered, in a form that compares.
#[derive(Debug, PartialEq)]
enum Answer {
    Value(u8),
    Cancelled,
    Propagated,
    Panicked(String),
    Failed(ErrorCode),
}

fn answer(ended: Result<u8, Run<u8>>) -> Answer {
    match ended {
        Ok(value) => Answer::Value(value),
        Err(Run::Cancelled) => Answer::Cancelled,
        Err(Run::Propagated) => Answer::Propagated,
        Err(Run::Panicked(message)) => Answer::Panicked(message),
        Err(Run::Failed(error)) => Answer::Failed(error.code),
        Err(Run::Done(value)) => panic!("{value} is no failure"),
    }
}

/// A request's answer and the asks for a run it made, when `first` runs at
/// once and each ask gets the next of `script`.
async fn answered(
    first: Option<Run<u8>>,
    reruns: Reruns,
    script: impl IntoIterator<Item = Option<Rerun<u8>>>,
) -> (Answer, Vec<(SnapshotVersion, StartKind)>) {
    let script = RefCell::new(script.into_iter().collect::<VecDeque<_>>());
    let asks = RefCell::new(Vec::new());
    let ended = with_reruns(
        first.map(run),
        at(1),
        reruns,
        None,
        || None,
        |version, kind, permit| {
            asks.borrow_mut().push((version, kind));
            let next = script.borrow_mut().pop_front().expect("one ask too many");
            ready(next.map(|next| (next, permit)))
        },
    )
    .await;
    assert!(script.borrow().is_empty(), "the script was not used up");
    (answer(ended), asks.into_inner())
}

/// The first run's answer stands, and nothing runs again.
#[tokio::test]
async fn a_finished_run_answers_without_another() {
    let found = answered(Some(Run::Done(7)), Reruns::TO_COMPLETION, []).await;
    assert_eq!(found, (Answer::Value(7), vec![]));
}

/// REQ-9922: each cancelled run is followed by one on the newer revision,
/// which the next ask counts its changes from.
#[tokio::test]
async fn each_rerun_asks_from_the_revision_of_the_run_before_it() {
    let found = answered(
        Some(Run::Cancelled),
        Reruns::AFTER_EDITS,
        [
            Some(started(Run::Cancelled, 4)),
            Some(started(Run::Cancelled, 9)),
            Some(started(Run::Done(3), 12)),
        ],
    )
    .await;
    let rerun = |writes| (at(writes), StartKind::Rerun);
    assert_eq!(
        found,
        (Answer::Value(3), vec![rerun(1), rerun(4), rerun(9)])
    );
}

/// A run that waited for a permit or an index asks for its first start, and
/// once a change cancels it, for a rerun.
#[tokio::test]
async fn a_deferred_run_asks_for_its_first_start_once() {
    let found = answered(
        None,
        Reruns::AFTER_EDITS,
        [
            Some(started(Run::Cancelled, 2)),
            Some(started(Run::Done(5), 3)),
        ],
    )
    .await;
    assert_eq!(
        found,
        (
            Answer::Value(5),
            vec![(at(1), StartKind::Initial), (at(2), StartKind::Rerun)]
        )
    );
}

/// REQ-9818, REQ-9922: edits never use up a request's reruns, however fast
/// the user types.
#[tokio::test]
async fn edits_never_exhaust_the_reruns() {
    let edits = (2..500).map(|writes| Some(started(Run::Cancelled, writes)));
    let script = edits.chain([Some(started(Run::Done(1), 500))]);
    let (answer, asks) = answered(Some(Run::Cancelled), Reruns::AFTER_EDITS, script).await;
    assert_eq!(answer, Answer::Value(1));
    assert_eq!(asks.len(), 499);
}

/// REQ-9816: work that never reruns ends with its first cancellation,
/// though a deferred start of it still gets its first run.
#[tokio::test]
async fn a_cancelled_run_that_never_reruns_ends() {
    let ran = answered(Some(Run::Cancelled), Reruns::NEVER, []).await;
    assert_eq!(ran, (Answer::Cancelled, vec![]));
    let deferred = answered(None, Reruns::NEVER, [Some(started(Run::Cancelled, 2))]).await;
    assert_eq!(
        deferred,
        (Answer::Cancelled, vec![(at(1), StartKind::Initial)])
    );
}

/// REQ-8309: a run that failed for a reason the same revision keeps fails
/// its request at once, whether it was the first or a later one.
#[tokio::test]
async fn a_run_that_did_not_end_by_a_change_is_final() {
    type EndingCase = fn() -> (Run<u8>, Answer);
    let endings: [EndingCase; 3] = [
        || (Run::Propagated, Answer::Propagated),
        || {
            (
                Run::Panicked("boom".into()),
                Answer::Panicked("boom".into()),
            )
        },
        || {
            (
                Run::Failed(failure()),
                Answer::Failed(ErrorCode::REQUEST_FAILED),
            )
        },
    ];
    for ending in endings {
        let (ended, expected) = ending();
        let first = answered(Some(ended), Reruns::TO_COMPLETION, []).await;
        assert_eq!(first, (expected, vec![]));
        let (ended, expected) = ending();
        let script = [Some(started(ended, 2))];
        let (later, asks) = answered(Some(Run::Cancelled), Reruns::TO_COMPLETION, script).await;
        assert_eq!((later, asks.len()), (expected, 1));
    }
}

/// REQ-9817, REQ-9865: an ask that gives no run ends the request as the
/// change that cancelled it does, and a missing index with its own error.
#[tokio::test]
async fn an_ask_that_gives_no_run_ends_the_request() {
    for (given, expected) in [
        (Some(Rerun::Refused), Answer::Cancelled),
        (Some(Rerun::Unindexed), Answer::Cancelled),
        (None, Answer::Cancelled),
        (
            Some(Rerun::Failed(failure())),
            Answer::Failed(ErrorCode::REQUEST_FAILED),
        ),
    ] {
        let (answer, asks) = answered(Some(Run::Cancelled), Reruns::ALWAYS, [given]).await;
        assert_eq!(answer, expected);
        assert_eq!(asks.len(), 1);
    }
}

/// REQ-9887: resuming work that took newer snapshots inside its run asks
/// for its rerun from the last of them, not from the run's start.
#[tokio::test]
async fn a_rerun_of_resuming_work_asks_from_its_last_snapshot() {
    let latest = Cell::new(at(6));
    let asked = RefCell::new(Vec::new());
    let ended = with_reruns(
        Some(run(Run::Cancelled)),
        at(1),
        Reruns::ALWAYS,
        None,
        || Some(latest.get()),
        |version, _, permit| {
            asked.borrow_mut().push(version);
            latest.set(at(20));
            let next = if version == at(20) {
                started(Run::Done(2), 21)
            } else {
                started(Run::Cancelled, 10)
            };
            ready(Some((next, permit)))
        },
    )
    .await;
    assert_eq!(answer(ended), Answer::Value(2));
    assert_eq!(asked.into_inner(), [at(6), at(20)]);
}

/// A pool of one permit, and the permit.
fn taken() -> (Arc<Semaphore>, Permit) {
    let pool = Arc::new(Semaphore::new(1));
    let permit = pool.clone().try_acquire_owned().unwrap();
    (pool, Some(Arc::new(permit)))
}

/// REQ-1300: a request keeps one permit across its reruns, and gives it
/// back when it ends, answered or not.
#[tokio::test]
async fn a_request_keeps_its_permit_across_reruns_until_it_ends() {
    for last in [Run::Done(1), Run::Propagated] {
        let (pool, permit) = taken();
        let last = RefCell::new(Some(last));
        let asks = Cell::new(0);
        let _ = with_reruns(
            Some(run(Run::Cancelled)),
            at(1),
            Reruns::ALWAYS,
            permit,
            || None,
            |_, _, permit| {
                assert!(permit.is_some(), "the ask carries the permit");
                assert_eq!(pool.available_permits(), 0);
                asks.set(asks.get() + 1);
                let ended = if asks.get() < 3 {
                    Run::Cancelled
                } else {
                    last.take().expect("three asks")
                };
                ready(Some((started(ended, asks.get()), permit)))
            },
        )
        .await;
        assert_eq!(asks.get(), 3);
        assert_eq!(pool.available_permits(), 1);
    }
}

/// REQ-1300: an ask may give the permit back to wait for the index without
/// it, and the run then goes on with the one the ask acquired instead.
#[tokio::test]
async fn an_ask_can_trade_the_permit_it_is_given() {
    let (pool, permit) = taken();
    let (other, acquired) = taken();
    let acquired = RefCell::new(acquired);
    let held = RefCell::new(Vec::new());
    let ended = with_reruns(
        Some(run(Run::Cancelled)),
        at(1),
        Reruns::ALWAYS,
        permit,
        || None,
        |_, _, permit| {
            drop(permit);
            held.borrow_mut()
                .push((pool.available_permits(), other.available_permits()));
            let (next, permit) = match acquired.take() {
                Some(permit) => (started(Run::Cancelled, 2), Some(permit)),
                None => (started(Run::Done(8), 3), None),
            };
            ready(Some((next, permit)))
        },
    )
    .await;
    assert_eq!(answer(ended), Answer::Value(8));
    // The second ask was given the traded permit and dropped that one too.
    assert_eq!(held.into_inner(), [(1, 0), (1, 1)]);
}

/// REQ-1299: dropping a request while its run is out gives its share of the
/// permit back.
#[tokio::test]
async fn a_dropped_request_gives_its_permit_back() {
    let (pool, permit) = taken();
    let mut request = Box::pin(with_reruns(
        Some(Box::pin(pending()) as Started<u8>),
        at(1),
        Reruns::ALWAYS,
        permit,
        || None,
        |_, _, _| ready(None),
    ));
    assert!(poll!(&mut request).is_pending());
    assert_eq!(pool.available_permits(), 0);
    drop(request);
    assert_eq!(pool.available_permits(), 1);
}
