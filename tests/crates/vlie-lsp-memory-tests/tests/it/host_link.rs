// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a daemon asks one of its sessions for memory (SPC-0755).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use vlie_lsp_memory::host_link::{HostLink, Relieve};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_test_mocks::lsp::{Events, Wire};

/// How many requests reached the main loop since the last call.
async fn asked(events: &mut Events<Relieve>) -> usize {
    events.within(Duration::from_millis(1)).await.len()
}

/// A request made before the session joined stays pending, and the host's
/// next one reaches the session.
#[tokio::test(start_paused = true)]
async fn a_request_waits_until_the_session_joins_and_flushes() {
    let link = HostLink::default();
    assert!(!link.relief_pending(), "nothing was asked");
    link.request_relief();
    assert!(link.relief_pending(), "kept before the session joins");

    let (client, mut events, _wire) = Wire::capture_events();
    link.bind_client(client);
    assert_eq!(asked(&mut events).await, 0, "joining asks nothing");
    link.request_relief();
    assert_eq!(asked(&mut events).await, 1);
    link.relieved();
    assert!(!link.relief_pending());
}

/// A session with work the flush would cancel answers a later request, so
/// each one wakes its main loop.
#[tokio::test(start_paused = true)]
async fn every_request_asks_a_session_that_has_not_flushed() {
    let link = HostLink::default();
    let (client, mut events, _wire) = Wire::capture_events();
    link.bind_client(client);
    for request in 0..3 {
        link.request_relief();
        assert_eq!(asked(&mut events).await, 1, "request {request}");
        assert!(link.relief_pending(), "request {request}");
    }
}

/// The host repeats its request while it is over its budget, and a session
/// gives its memory once for it.
#[tokio::test(start_paused = true)]
async fn a_session_flushes_once_until_the_budget_holds() {
    let link = HostLink::default();
    let (client, mut events, _wire) = Wire::capture_events();
    link.bind_client(client);
    link.request_relief();
    link.relieved();
    assert_eq!(asked(&mut events).await, 1);
    link.request_relief();
    assert_eq!(asked(&mut events).await, 0);
    assert!(!link.relief_pending());

    link.budget_held();
    assert!(!link.relief_pending());
    link.request_relief();
    assert_eq!(asked(&mut events).await, 1, "over the budget again");
    assert!(link.relief_pending());
}

/// The budget can hold again before the session gets to its flush. Its late
/// report then stands for no request, so the next one is asked.
#[tokio::test(start_paused = true)]
async fn a_flush_after_the_budget_held_answers_no_later_request() {
    let link = HostLink::default();
    let (client, mut events, _wire) = Wire::capture_events();
    link.bind_client(client);
    link.request_relief();
    link.budget_held();
    assert!(!link.relief_pending(), "the request was taken back");
    link.relieved();
    assert_eq!(asked(&mut events).await, 1);
    link.request_relief();
    assert!(link.relief_pending());
    assert_eq!(asked(&mut events).await, 1);
}

/// SPC-0260: a new leader takes the requests over from the old one.
#[tokio::test(start_paused = true)]
async fn requests_go_to_the_current_leader_alone() {
    let link = HostLink::default();
    let (first, mut of_first, _first_wire) = Wire::capture_events();
    let (second, mut of_second, _second_wire) = Wire::capture_events();
    link.bind_client(first);
    link.request_relief();
    assert_eq!(asked(&mut of_first).await, 1);
    link.bind_client(second);
    link.request_relief();
    assert_eq!(asked(&mut of_second).await, 1);
    assert_eq!(asked(&mut of_first).await, 0);
}

/// A leader that left loses no request: the next leader gets the next one.
#[tokio::test(start_paused = true)]
async fn a_request_to_a_leader_that_left_stays_pending() {
    let link = HostLink::default();
    link.bind_client(Client::closed(Arc::new(CapabilityFilter::new())));
    link.request_relief();
    assert!(link.relief_pending());
    let (client, mut events, _wire) = Wire::capture_events();
    link.bind_client(client);
    link.request_relief();
    assert_eq!(asked(&mut events).await, 1);
}

#[test]
fn the_host_reads_what_the_session_published_last() {
    let link = HostLink::default();
    assert_eq!(link.roots(), Vec::<PathBuf>::new());
    assert_eq!(link.memo_bytes(), None, "not measured yet");
    for (roots, bytes) in [(vec!["/a", "/b"], 7), (vec!["/b"], 0), (vec![], 9)] {
        let roots: Vec<_> = roots.into_iter().map(PathBuf::from).collect();
        link.publish_roots(roots.clone());
        link.publish_memo_bytes(bytes);
        assert_eq!(link.roots(), roots);
        assert_eq!(link.memo_bytes(), Some(bytes));
    }
}
