// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The ticker that lets the main loop look at the quiet period.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_lsp_memory::{Action, Idle, IdleTick, start};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_test_mocks::lsp::{Events, Wire};

/// How many ticks the main loop takes in `millis`.
async fn ticks(events: &mut Events<IdleTick>, millis: u64) -> usize {
    events.within(Duration::from_millis(millis)).await.len()
}

/// Run the last action of the quiet period, which parks the ticker.
fn finish(idle: &mut Idle) {
    idle.complete(Action::Measure);
    idle.park_if_finished();
}

/// Ticks come at once and then each second, so at 0, 1, 2, 3 and 4 seconds.
#[tokio::test(start_paused = true)]
async fn a_ticker_looks_at_once_and_then_each_second() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    assert_eq!(ticks(&mut events, 1500).await, 0, "not started");
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    assert_eq!(ticks(&mut events, 4000).await, 4);
}

/// SPC-0260: an idle server doesn't wake its main loop each second. Only the
/// last action ends the period, because the others leave it to come.
#[tokio::test(start_paused = true)]
async fn only_the_last_action_parks_the_ticker() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    for action in [Action::Flush, Action::Sweep] {
        idle.complete(action);
        idle.park_if_finished();
        assert_eq!(ticks(&mut events, 2000).await, 2, "{action:?}");
    }
    finish(&mut idle);
    assert_eq!(ticks(&mut events, 60_000).await, 0);
}

#[tokio::test(start_paused = true)]
async fn activity_wakes_a_parked_ticker_for_every_quiet_period() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    for period in 0..3 {
        finish(&mut idle);
        assert_eq!(ticks(&mut events, 5000).await, 0, "period {period}");
        idle.active(Instant::now());
        assert_eq!(ticks(&mut events, 900).await, 0, "a second from now");
        assert_eq!(ticks(&mut events, 3000).await, 3, "period {period}");
    }
}

/// The purge the 64th edit leaves due needs a tick, and the edits before it
/// need none.
#[tokio::test(start_paused = true)]
async fn the_sixty_fourth_edit_wakes_a_parked_ticker() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    finish(&mut idle);
    for _ in 0..63 {
        idle.edited();
    }
    assert_eq!(ticks(&mut events, 5000).await, 0);
    idle.edited();
    assert_eq!(ticks(&mut events, 2500).await, 2);
}

/// The client can act between the last action and the ticker's next look.
#[tokio::test(start_paused = true)]
async fn activity_right_after_the_last_action_loses_no_tick() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    finish(&mut idle);
    idle.active(Instant::now());
    assert_eq!(ticks(&mut events, 3000).await, 3);
    finish(&mut idle);
    assert_eq!(ticks(&mut events, 10_000).await, 0, "it parks again");
}

/// A leader that leaves must not drive the workspace, parked or not.
#[tokio::test(start_paused = true)]
async fn a_stopped_ticker_sends_nothing_more() {
    for parked in [false, true] {
        let (client, mut events, _wire) = Wire::capture_events();
        let mut idle = Idle::default();
        start(&mut idle, &client);
        assert_eq!(ticks(&mut events, 500).await, 1);
        if parked {
            finish(&mut idle);
            assert_eq!(ticks(&mut events, 2000).await, 0);
        }
        idle.stop_ticker();
        idle.active(Instant::now());
        assert_eq!(ticks(&mut events, 5000).await, 0, "parked: {parked}");
    }
}

/// SPC-0260: the workspace has one ticker, on its current leader.
#[tokio::test(start_paused = true)]
async fn a_new_leader_takes_the_ticker_over() {
    let (first, mut of_first, _first_wire) = Wire::capture_events();
    let (second, mut of_second, _second_wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &first);
    assert_eq!(ticks(&mut of_first, 500).await, 1);
    start(&mut idle, &second);
    assert_eq!(ticks(&mut of_second, 2500).await, 3);
    assert_eq!(ticks(&mut of_first, 0).await, 0);
}

/// A workspace whose quiet period is over stays parked for a new leader,
/// which wakes it as the old one would.
#[tokio::test(start_paused = true)]
async fn a_new_leader_finds_a_finished_period_parked() {
    let mut idle = Idle::default();
    finish(&mut idle);
    let (client, mut events, _wire) = Wire::capture_events();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 5000).await, 0);
    idle.active(Instant::now());
    assert_eq!(ticks(&mut events, 1500).await, 1);
}

#[tokio::test(start_paused = true)]
async fn the_ticker_ends_with_the_workspace() {
    let (client, mut events, _wire) = Wire::capture_events();
    let mut idle = Idle::default();
    start(&mut idle, &client);
    assert_eq!(ticks(&mut events, 500).await, 1);
    drop(idle);
    assert_eq!(ticks(&mut events, 5000).await, 0);
}

/// A ticker that found its connection closed ends, and holds the connection
/// no longer.
#[tokio::test(start_paused = true)]
async fn a_closed_connection_ends_its_ticker() {
    let filter = Arc::new(CapabilityFilter::new());
    let mut idle = Idle::default();
    start(&mut idle, &Client::closed(Arc::clone(&filter)));
    assert!(Arc::strong_count(&filter) > 1, "held by the ticker");
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(Arc::strong_count(&filter), 1);
}
