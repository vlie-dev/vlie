// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak};

use tokio::sync::oneshot;
use vlie_runtime::context::{
    Context, OncePerContext, adopt, carry, carry_tasks, current, scope_tasks, spawn, without,
};

fn here() -> Option<u32> {
    current()?.get::<u32>().map(|value| *value)
}

#[test]
fn work_for_no_caller_ends_back_in_the_callers_context() {
    let _entered = Context::new(Arc::new(7_u32)).enter();
    assert_eq!(without(here), None);
    assert_eq!(here(), Some(7));
}

#[tokio::test]
async fn ending_a_session_cancels_only_its_detached_tasks() {
    let other = spawn(std::future::pending());
    let mut task = None;
    scope_tasks(async {
        let (started, waiting) = oneshot::channel();
        task = Some({
            let _entered = Context::new(Arc::new(9_u32)).enter();
            spawn(async move {
                assert_eq!(here(), Some(9));
                started.send(()).unwrap();
                std::future::pending::<()>().await;
            })
        });
        waiting.await.unwrap();
    })
    .await;
    let task = task.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert!(!other.is_finished());
    assert_eq!(here(), None);
    other.abort();
}

#[test]
fn a_context_lasts_as_long_as_its_guard_and_nests() {
    assert_eq!(here(), None);
    let outer = Context::new(Arc::new(1_u32)).enter();
    {
        let _inner = Context::new(Arc::new(2_u32)).enter();
        assert_eq!(here(), Some(2));
    }
    assert_eq!(here(), Some(1));
    assert!(current().unwrap().get::<String>().is_none());
    drop(outer);
    assert_eq!(here(), None);
}

#[test]
fn carried_work_runs_in_the_context_it_was_handed_over_in() {
    let work = {
        let _entered = Context::new(Arc::new(7_u32)).enter();
        carry(here)
    };
    let seen = std::thread::spawn(|| (work(), here())).join().unwrap();
    assert_eq!(seen, (Some(7), None));
}

fn context(value: u32) -> Context {
    Context::new(Arc::new(value))
}

/// A thread that serves one caller works in its context from then on, and can
/// be given another or none.
#[test]
fn an_adopted_context_lasts_until_the_next_one() {
    std::thread::spawn(|| {
        for value in [Some(1), Some(2), None] {
            adopt(value.map(context));
            assert_eq!(here(), value);
            assert_eq!(without(here), None);
            assert_eq!(here(), value);
        }
    })
    .join()
    .unwrap();
    assert_eq!(here(), None, "the contexts of threads are their own");
}

/// The clones of a context are one caller, and the last of them frees it.
#[test]
fn a_context_lives_as_long_as_someone_works_in_it() {
    let value = Arc::new(5_u32);
    let alive = Arc::downgrade(&value);
    let work = {
        let _entered = Context::new(value).enter();
        carry(here)
    };
    assert_eq!(alive.strong_count(), 1);
    assert_eq!(work(), Some(5));
    assert_eq!(alive.strong_count(), 0);
}

/// What carried work logs belongs to the span it was handed over in.
#[test]
fn carried_work_runs_in_the_callers_span() {
    tracing::subscriber::with_default(tracing_subscriber::registry(), || {
        let current_span = || tracing::Span::current().id();
        let span = tracing::info_span!("request");
        let work = span.in_scope(|| carry(current_span));
        assert!(span.id().is_some());
        assert_eq!(work(), span.id());
        assert_eq!(current_span(), None);
    });
}

/// A future that waits lets others run on its thread, and finds its caller's
/// context again when it goes on.
#[tokio::test]
async fn a_task_works_in_its_context_on_every_poll() {
    let (first, second) = {
        let task = |value| {
            let _entered = context(value).enter();
            let (sender, receiver) = oneshot::channel();
            spawn(async move {
                let mut seen = vec![here()];
                for _ in 0..3 {
                    tokio::task::yield_now().await;
                    seen.push(here());
                }
                sender.send(seen).unwrap();
            });
            receiver
        };
        (task(1), task(2))
    };
    assert_eq!(first.await.unwrap(), [Some(1); 4]);
    assert_eq!(second.await.unwrap(), [Some(2); 4]);
    assert_eq!(here(), None);
}

/// A session gives back what its future does, and a task that is done before
/// the end of the session was not cancelled.
#[tokio::test]
async fn a_session_returns_its_result_and_lets_tasks_finish() {
    let done = Arc::new(AtomicU32::new(0));
    let result = scope_tasks(async {
        let done = done.clone();
        spawn(async move {
            done.store(1, Ordering::Relaxed);
        })
        .await
        .unwrap();
        "result"
    })
    .await;
    assert_eq!(result, "result");
    assert_eq!(done.load(Ordering::Relaxed), 1);
}

/// Waits for the end of a task that never ends by itself, which its session
/// must bring about.
async fn ended(task: tokio::task::JoinHandle<()>) {
    tokio::time::timeout(std::time::Duration::from_secs(20), task)
        .await
        .expect("the session ends the task")
        .unwrap();
}

/// The writer of a session runs beside it, on a thread that serves others. The
/// tasks it starts in the session's turn end with the session, and those it
/// starts afterwards don't.
#[tokio::test]
async fn a_writer_starts_tasks_for_the_session_it_serves() {
    let (during, after) = scope_tasks(async {
        let turn = carry_tasks();
        tokio::spawn(async move {
            let during = {
                let _turn = turn();
                spawn(std::future::pending())
            };
            (during, spawn(std::future::pending()))
        })
        .await
        .unwrap()
    })
    .await;
    ended(during).await;
    assert!(!after.is_finished());
    after.abort();
}

/// A session inside another has its own lifetime, and the outer one goes on.
#[tokio::test]
async fn nested_sessions_end_their_own_tasks() {
    let (outer, sibling) = scope_tasks(async {
        let (inner, inner_sibling) =
            scope_tasks(async { (spawn(std::future::pending()), spawn(std::future::pending())) })
                .await;
        let outer = spawn(std::future::pending());
        let sibling = spawn(std::future::pending());
        ended(inner).await;
        ended(inner_sibling).await;
        assert!(!outer.is_finished());
        assert!(!sibling.is_finished());
        (outer, sibling)
    })
    .await;
    ended(outer).await;
    ended(sibling).await;
}

#[test]
fn each_context_is_first_once() {
    let once = OncePerContext::default();
    let (one, other) = (context(1), context(1));
    for context in [&one, &other] {
        let _entered = context.clone().enter();
        assert!(once.is_first());
        assert!(!once.is_first());
    }
    assert!(once.is_first(), "outside them");
    assert!(!once.is_first());
}

/// Nothing is kept of a caller that is gone, and forgetting it leaves the
/// callers that are still there known.
#[test]
fn an_ended_context_is_released_and_the_others_stay_known() {
    let once = OncePerContext::default();
    let live = context(0);
    let is_first = |context: &Context| {
        let _entered = context.clone().enter();
        once.is_first()
    };
    assert!(is_first(&live));
    let ended: Vec<Weak<u32>> = (1..50)
        .map(|value| {
            let value = Arc::new(value);
            let ended = Arc::downgrade(&value);
            assert!(is_first(&Context::new(value)), "a new one each time");
            ended
        })
        .collect();
    assert!(ended.iter().all(|value| value.upgrade().is_none()));
    assert!(!is_first(&live));
}

/// Callers can be found at the same time by several threads, and one of them
/// does what is to be done.
#[test]
fn one_thread_of_a_context_is_first() {
    let once = OncePerContext::default();
    let _entered = context(1).enter();
    let first: usize = std::thread::scope(|scope| {
        let threads = [(); 8].map(|()| scope.spawn(carry(|| usize::from(once.is_first()))));
        threads.map(|thread| thread.join().unwrap()).iter().sum()
    });
    assert_eq!(first, 1);
}
