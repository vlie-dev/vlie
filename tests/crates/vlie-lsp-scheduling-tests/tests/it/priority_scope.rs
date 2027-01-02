// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use futures::poll;
use serde_json::Value;
use tokio::sync::Semaphore;
use tower::Service as _;
use vlie_lsp_scheduling::priority::{background_call, carry_background, claim_background_pool};

use crate::priority::{Response, layer_of, request, service};

fn done() -> Response {
    Box::pin(std::future::ready(Ok(Value::Null)))
}

/// Whether the pool a handler on this thread would claim now is `pool`.
/// Claiming it makes the handler the owner of the request's permit.
fn claims(pool: &Arc<Semaphore>) -> bool {
    claim_background_pool().is_some_and(|claimed| Arc::ptr_eq(&claimed, pool))
}

/// REQ-1300: a handler sees the budget's own pool while it is dispatched, and
/// nothing before or after, when what it claimed would belong to no request.
#[tokio::test]
async fn the_pool_is_exposed_only_while_a_request_is_dispatched() {
    let layer = layer_of(1);
    let pool = layer.budget().pool();
    assert!(claim_background_pool().is_none());
    let mut seen = None;
    let mut service = service(&layer, || {
        seen = claim_background_pool();
        done()
    });
    let response = service.call(request("workspace/symbol"));
    assert!(claim_background_pool().is_none(), "after the dispatch");
    response.await.unwrap();
    drop(service);
    assert!(seen.is_some_and(|seen| Arc::ptr_eq(&seen, &pool)));
}

/// REQ-1300: an interactive request takes no permit, so its handler finds
/// no pool to take one from.
#[tokio::test]
async fn an_interactive_request_exposes_no_pool() {
    let mut seen = None;
    let mut service = service(&layer_of(1), || {
        seen = claim_background_pool();
        done()
    });
    service.call(request("textDocument/hover")).await.unwrap();
    drop(service);
    assert!(seen.is_none());
}

/// A handler that panics while it is dispatched leaves no pool behind for
/// the next request of the thread.
#[test]
fn a_panicking_dispatch_leaves_no_pool_behind() {
    let mut service = service(&layer_of(1), || panic!("a handler bug"));
    let called = catch_unwind(AssertUnwindSafe(|| {
        drop(service.call(request("workspace/symbol")));
    }));
    assert!(called.is_err());
    assert!(claim_background_pool().is_none());
}

/// A dispatch inside another one exposes its own pool and then the outer
/// one again, and its claim says nothing about the outer request.
#[tokio::test]
async fn a_nested_dispatch_restores_the_outer_pool() {
    let (outer, inner) = (Arc::new(Semaphore::new(1)), Arc::new(Semaphore::new(1)));
    let _spent = (
        outer.clone().try_acquire_owned().unwrap(),
        inner.clone().try_acquire_owned().unwrap(),
    );
    let mut nested = None;
    let response = background_call(outer.clone(), || {
        nested = Some(background_call(inner.clone(), || {
            assert!(claims(&inner));
            done()
        }));
        done()
    });
    // The inner request owns its permit and runs on. The outer one claimed
    // nothing, so the layer waits for a permit for it.
    assert!(poll!(nested.expect("a nested response")).is_ready());
    assert!(poll!(response).is_pending());

    let response = background_call(outer.clone(), || {
        drop(background_call(inner.clone(), done));
        assert!(claims(&outer), "the outer pool is back");
        done()
    });
    assert!(poll!(response).is_ready());
}

/// REQ-1300: the workspace writer dispatches the handler on its own thread,
/// where a claim counts for the request that waits on the transport's.
#[tokio::test]
async fn a_claim_on_the_writer_thread_reaches_the_request() {
    for claimed in [true, false] {
        let pool = Arc::new(Semaphore::new(1));
        let _spent = pool.clone().try_acquire_owned().unwrap();
        let response = background_call(pool.clone(), || {
            let background = carry_background();
            let pool = &pool;
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    assert!(claim_background_pool().is_none(), "before the turn");
                    let turn = background();
                    assert!(!claimed || claims(pool));
                    drop(turn);
                    assert!(claim_background_pool().is_none(), "after the turn");
                });
            });
            done()
        });
        // An unclaimed request waits for the permit that is taken.
        assert_eq!(poll!(response).is_ready(), claimed);
    }
}

/// A turn that serves no background request hides the pool of the thread it
/// runs on, and gives it back when it ends.
#[tokio::test]
async fn a_turn_without_a_pool_hides_the_one_of_its_thread() {
    let idle = carry_background();
    let pool = Arc::new(Semaphore::new(1));
    let response = background_call(pool.clone(), || {
        let turn = idle();
        assert!(claim_background_pool().is_none(), "during the turn");
        drop(turn);
        assert!(claims(&pool), "after the turn");
        done()
    });
    response.await.unwrap();
}
