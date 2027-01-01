// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_runtime::context::{Context, carry, current, scope_tasks, spawn, without};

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
        let (started, waiting) = tokio::sync::oneshot::channel();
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
