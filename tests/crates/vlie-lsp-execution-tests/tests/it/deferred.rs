// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use async_lsp::ErrorCode;
use vlie_lsp_execution::deferred::{IndexState, Parked, PendingTurn, Rebuilds, SnapshotWanted};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_scheduling::revisions::SnapshotVersion;

/// The server state of these turns: who took one.
type Turns = Vec<u64>;

fn turn(number: u64) -> SnapshotWanted<Turns> {
    SnapshotWanted::new(true, false, move |turns: &mut Turns| turns.push(number))
}

/// A turn of connection `owner`, and its caller's wait for it.
fn parked(owner: u64) -> (Parked<Turns>, PendingTurn<Turns>) {
    let wanted = turn(owner);
    let pending = wanted.pending();
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let parked = Parked {
        owner,
        client,
        wanted,
    };
    (parked, pending)
}

fn failed() -> IndexState {
    IndexState::Failed {
        code: ErrorCode::REQUEST_FAILED,
        message: "no build tool".to_owned(),
    }
}

/// A turn runs on the state it is given while its caller waits for it.
#[test]
fn a_turn_runs_on_the_state_it_is_given() {
    let wanted = turn(3);
    let pending = wanted.pending();
    assert!(wanted.is_pending());
    let mut turns = Turns::new();
    wanted.run(&mut turns);
    assert_eq!(turns, [3]);
    // The caller's guard outlives the turn it waited for.
    drop(pending);
    assert_eq!(turns, [3]);
}

/// REQ-1299: a caller that stops waiting drops the work its turn captured
/// at once, and the turn that still arrives does nothing.
#[test]
fn a_turn_nobody_waits_for_drops_its_work_and_does_nothing() {
    let captured = Arc::new(());
    let owned = captured.clone();
    let wanted = SnapshotWanted::new(false, false, move |turns: &mut Turns| {
        drop(owned);
        turns.push(1);
    });
    let pending = wanted.pending();
    assert_eq!(Arc::strong_count(&captured), 2);
    drop(pending);
    assert_eq!(Arc::strong_count(&captured), 1);
    assert!(!wanted.is_pending());
    let mut turns = Turns::new();
    wanted.run(&mut turns);
    assert!(turns.is_empty());
}

/// An event a closed connection drops takes its work with it, though the
/// caller still waits, so the caller's reply channel closes.
#[test]
fn a_dropped_event_drops_its_work() {
    let captured = Arc::new(());
    let owned = captured.clone();
    let wanted = SnapshotWanted::new(false, false, move |_: &mut Turns| drop(owned));
    let pending = wanted.pending();
    drop(wanted);
    assert_eq!(Arc::strong_count(&captured), 1);
    drop(pending);
}

/// REQ-9865: a turn waits only for the scans it needs, and a scan
/// that failed has ended.
#[test]
fn a_turn_waits_for_each_scan_it_needs() {
    for (needs_index, needs_membership) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let wanted = SnapshotWanted::new(needs_index, needs_membership, |_: &mut Turns| ());
        for (index, building) in [
            (IndexState::Ready, false),
            (IndexState::Building, true),
            (failed(), false),
        ] {
            for discovering in [false, true] {
                assert_eq!(
                    wanted.waits(&index, discovering),
                    (needs_index && building) || (needs_membership && discovering),
                    "needs {needs_index} and {needs_membership}: {index:?}, {discovering}"
                );
            }
        }
    }
}

/// REQ-9897: a turn bound to its workspace is current only there and only
/// while its caller waits. Revision counts of two workspaces may be equal,
/// so they can't tell.
#[test]
fn a_bound_turn_is_current_only_in_its_workspace() {
    let (own, other) = (
        Rebuilds::<Turns>::default().identity(),
        Rebuilds::<Turns>::default().identity(),
    );
    let bound = turn(1).bind(own.clone());
    assert!(bound.current(&own));
    assert!(!bound.current(&other));
    let unbound = turn(2);
    assert!(unbound.current(&own) && unbound.current(&other));
    drop(bound.pending());
    assert!(!bound.current(&own), "nobody waits for it");
}

/// REQ-9865: a reload starts an indexing, whose end makes the index ready
/// unless it failed, and the next indexing starts over.
#[test]
fn the_index_follows_its_scans() {
    let mut rebuilds = Rebuilds::<Turns>::default();
    let state = |rebuilds: &Rebuilds<Turns>| (rebuilds.is_ready(), rebuilds.is_building());
    assert_eq!(state(&rebuilds), (true, false), "no workspace folders");

    rebuilds.reloaded();
    assert_eq!(state(&rebuilds), (false, true));
    assert!(rebuilds.indexed());
    assert_eq!(state(&rebuilds), (true, false));

    rebuilds.indexing();
    assert_eq!(rebuilds.index(), &IndexState::Building);
    rebuilds.indexing_failed(ErrorCode::REQUEST_FAILED, "no build tool".to_owned());
    assert_eq!(state(&rebuilds), (false, false));
    assert!(!rebuilds.indexed(), "the failed scan's end is no index");
    assert_eq!(rebuilds.index(), &failed());

    rebuilds.indexing();
    assert!(rebuilds.indexed());
    assert_eq!(rebuilds.index(), &IndexState::Ready);
}

/// REQ-9897: a reload and a storage rebuild each count on their own, next
/// to the counts the caller keeps, and an indexing is neither.
#[test]
fn the_version_counts_reloads_and_rebuilds_apart() {
    let mut rebuilds = Rebuilds::<Turns>::default();
    assert_eq!(rebuilds.version(3, 9), SnapshotVersion::new(3, 0, 0, 9));
    rebuilds.reloaded();
    rebuilds.storage_rebuilt();
    rebuilds.storage_rebuilt();
    rebuilds.indexing();
    rebuilds.indexed();
    assert_eq!(rebuilds.version(3, 9), SnapshotVersion::new(3, 1, 2, 9));
    assert_eq!(rebuilds.reloads(), 1);
}

/// The identity names the workspace and not its revision, so it outlives
/// every reload and rebuild.
#[test]
fn the_identity_survives_reloads_and_rebuilds() {
    let mut rebuilds = Rebuilds::<Turns>::default();
    let identity = rebuilds.identity();
    rebuilds.reloaded();
    rebuilds.storage_rebuilt();
    assert!(Arc::ptr_eq(&rebuilds.identity(), &identity));
}

/// REQ-9865: the turns a scan kept waiting come back once, in the order
/// they were asked for, and each still knows its connection.
#[test]
fn parked_turns_come_back_once_in_order() {
    let mut rebuilds = Rebuilds::default();
    let mut callers = Vec::new();
    for owner in [4, 2, 9] {
        let (turn, pending) = parked(owner);
        rebuilds.park(turn);
        callers.push(pending);
    }
    let mut turns = Turns::new();
    let mut owners = Vec::new();
    for parked in rebuilds.take_waiting() {
        owners.push(parked.owner);
        parked.wanted.run(&mut turns);
    }
    assert_eq!(owners, [4, 2, 9]);
    assert_eq!(turns, [4, 2, 9]);
    assert!(rebuilds.take_waiting().is_empty());
}

/// A long scan under a stream of cancelled requests keeps a bounded number
/// of their turns, and loses none that a caller waits for.
#[test]
fn cancelled_turns_never_pile_up_behind_a_scan() {
    let mut rebuilds = Rebuilds::default();
    let mut callers = Vec::new();
    for owner in 0..1000 {
        let (turn, pending) = parked(owner);
        rebuilds.park(turn);
        if owner % 100 == 0 {
            callers.push(pending);
        }
    }
    let waiting = rebuilds.take_waiting();
    assert!(waiting.len() <= 64, "{} turns parked", waiting.len());
    let live: Vec<u64> = waiting
        .iter()
        .filter(|parked| parked.wanted.is_pending())
        .map(|parked| parked.owner)
        .collect();
    assert_eq!(
        live,
        (0..10).map(|hundred| hundred * 100).collect::<Vec<_>>()
    );
}
