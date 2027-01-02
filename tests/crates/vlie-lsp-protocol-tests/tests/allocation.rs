// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tables of running requests cost once a burst of them is over.
//!
//! An executable has one allocator, so this file is its own binary.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::future::pending;
use std::sync::Arc;

use async_lsp::{AnyRequest, ResponseError};
use gen_lsp_types::{LspRequestMethod, MessageDirection, ProgressToken, Request};
use serde_json::{Value, json};
use tower::{Layer, Service};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::concurrency::ConcurrencyLayer;
use vlie_lsp_protocol::router::Router;
use vlie_test_support as _;

thread_local! {
    /// The bytes this thread has allocated, and those it has given back.
    static BYTES: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Counts by thread, so the tests of this binary don't count each other.
struct Counting;

fn count(allocated: usize, freed: usize) {
    // A thread that ends frees after its counter has gone.
    let _ = BYTES.try_with(|bytes| {
        let (before, gone) = bytes.get();
        bytes.set((before + allocated, gone + freed));
    });
}

// SAFETY: every call goes to the system's allocator as it came, and counting neither allocates nor
// unwinds.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 0);
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(0, layout.size());
        // SAFETY: the caller keeps the contract of `dealloc`, and `alloc` gave `at`.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The requests of one burst, far more than a table keeps room for.
const BURST: i32 = 8192;

fn live() -> usize {
    let (allocated, freed) = BYTES.get();
    allocated - freed
}

/// Starts a burst with `start`, ends it, and checks what it leaves: a table of this many entries
/// takes more than 128 KiB, and a later single request needs only a small one. Small traffic both
/// before and after a burst reuses the retained small table without growing live memory.
fn burst_is_reclaimed<T>(name: &str, mut start: impl FnMut(i32) -> T) {
    // Warm the initial small table with one entry and drop it: the small capacity is retained
    // rather than freed back to zero on every single completed request/stream.
    drop(start(0));
    let baseline = live();
    for id in 1..16 {
        let held = start(id);
        drop(held);
        assert_eq!(
            live(),
            baseline,
            "{name}: sequential small registration {id} leaked or grew table capacity"
        );
    }

    let mut running = Vec::with_capacity(BURST.unsigned_abs() as usize);
    let before = live();
    running.extend((0..BURST).map(&mut start));
    let peak = live() - before;
    assert!(peak > 128 * 1024, "{name}: {peak} bytes for the burst");
    let (allocated, _) = BYTES.get();
    running.clear();
    let moved = BYTES.get().0 - allocated;
    let left = live().saturating_sub(before);
    assert!(left < 16 * 1024, "{name}: {left} bytes left of {peak}");
    assert!(moved < peak, "{name}: {moved} bytes moved to free {peak}");

    // Repeated small traffic after the burst reuses the retained small table capacity.
    let post_burst = live();
    for round in 0..8 {
        let small: Vec<_> = (0..4).map(|offset| start(round * 10 + offset)).collect();
        drop(small);
        assert_eq!(
            live(),
            post_burst,
            "{name}: post-burst small batch {round} grew retained table capacity"
        );
    }
}

fn closed() -> Client {
    Client::closed(Arc::new(CapabilityFilter::new()))
}

/// The streams of partial results give back the memory of a burst.
#[test]
fn a_burst_of_streams_is_reclaimed() {
    let client = closed();
    burst_is_reclaimed("streams", |id| {
        client
            .partials()
            .register(ProgressToken::Int(id), "workspace/symbol")
            .unwrap()
    });
}

/// The requests in flight give back the memory of a burst.
#[test]
fn a_burst_of_requests_is_reclaimed() {
    enum Hold {}
    impl Request for Hold {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/hold");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let client = closed();
    let mut router = Router::new((), client.filter().clone());
    router.request::<Hold, _>(|(), _| pending::<Result<Value, ResponseError>>());
    let mut service = ConcurrencyLayer::new(&client).layer(router);
    burst_is_reclaimed("requests", |id| {
        let request: AnyRequest =
            serde_json::from_value(json!({"id": id, "method": "test/hold", "params": null}))
                .unwrap();
        service.call(request)
    });
}
