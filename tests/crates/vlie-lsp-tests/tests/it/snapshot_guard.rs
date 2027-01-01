// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot-guard integration tests over the session boundary.

use std::sync::mpsc;

use std::time::{Duration, Instant};

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use vlie_lsp_session::{executor, guard::Update, server::ServerState, window};
use vlie_lsp_protocol::uri;
use vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS;
use vlie_lsp_tests::wire::{Wire, hold_until_cancelled};
/// REQ-8796: sixteen live snapshots at a write leave the guard idle,
/// with nothing logged or shown.
#[tokio::test]
async fn sixteen_snapshots_leave_the_guard_idle() {
    let (client, mut wire) = Wire::capture();
    let mut state = ServerState::new(client);
    let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    assert_eq!(
        state.guard_snapshots(Update::Document, Instant::now()),
        None
    );
    // The pipe keeps the order, so the marker shows nothing came first.
    window::log_warning(&state.client, "end of notifications");
    let marker = wire.next().await;
    assert_eq!(marker["params"]["message"], "end of notifications");
    drop(held);
}

/// REQ-8796: a breach log names the update, the background permits
/// taken, read before the breach releases any, the queued snapshots it
/// released and the claimed ones the write cancels.
#[tokio::test]
async fn a_breach_log_counts_the_handles_and_permits() {
    let (client, mut wire) = Wire::capture();
    let mut state = ServerState::new(client);
    let budget = vlie_lsp_scheduling::priority::PriorityLayer::new(32).budget();
    let permits: Vec<_> = (0..5).map(|_| budget.pool().try_acquire_owned()).collect();
    assert!(permits.iter().all(Result::is_ok));
    state.background = Some(budget);
    // Three runs wait for a thread and fourteen hold their snapshots.
    let queued: Vec<_> = (0..3)
        .map(|_| {
            let snapshot = state.snapshot();
            state.workspace.snapshots.hand_off(snapshot)
        })
        .collect();
    let claimed: Vec<_> = (0..14).map(|_| state.snapshot()).collect();
    let breach = state.guard_snapshots(Update::Disk, Instant::now());
    assert_eq!(breach.map(|b| b.released), Some(3));
    let logged = wire.next().await;
    assert_eq!(
        logged["params"]["message"],
        "17 database snapshots were live at a disk change (limit 16, 5 of 32 background \
     permits taken): released 3 queued for analysis and cancelled the 14 claimed",
        "{logged}"
    );
    assert_eq!(state.workspace.db.outstanding_snapshots(), 14);
    drop((queued, claimed, permits));
}

/// REQ-8796: each write past 16 live snapshots logs a warning, and the
/// third within 60 seconds also shows one, but a fourth within the
/// minute shows none.
#[tokio::test]
async fn breaches_log_and_the_third_in_a_minute_warns() {
    let (client, mut wire) = Wire::capture();
    let mut state = ServerState::new(client);
    let held: Vec<_> = (0..=MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let t0 = Instant::now();
    let mut methods = Vec::new();
    for seconds in [0, 10, 20, 30] {
        let breach =
            state.guard_snapshots(Update::Document, t0 + Duration::from_secs(seconds));
        assert!(breach.is_some(), "a breach at {seconds} s");
    }
    window::log_warning(&state.client, "end of notifications");
    loop {
        let message = wire.next().await;
        if message["params"]["message"] == "end of notifications" {
            break;
        }
        assert_eq!(message["params"]["type"], 2, "{message}");
        methods.push(message["method"].as_str().unwrap_or_default().to_owned());
    }
    assert_eq!(
        methods,
        [
            "window/logMessage",
            "window/logMessage",
            "window/logMessage",
            // The notice is logged too, since the client doesn't log a popup.
            "window/logMessage",
            "window/showMessage",
            "window/logMessage",
        ]
    );
    drop(held);
}

/// The text the held document opens with.
const OPENED: &str = "class A {}";

/// A test request whose runs on the opened text hold their snapshot
/// until a write cancels them, and whose runs on the edited text answer
/// it.
enum HeldText {}

impl Request for HeldText {
    type Params = Value;
    type Result = Option<String>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/heldText");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// REQ-8796, REQ-9818, REQ-9922: an edit that finds 17 live snapshots
/// logs the breach, and the request it cancelled still answers on the
/// edited text, never with `ContentModified`.
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_past_the_limit_still_answers_on_the_new_text() {
    let (started, holding) = mpsc::channel();
    // A job takes its snapshot only once it has a background permit,
    // so the budget must fit every holder beside the server's own jobs,
    // which may still hold permits, for the write to find them all live.
    let budget = vlie_lsp_scheduling::priority::PriorityLayer::new(2 * MAX_OUTSTANDING_SNAPSHOTS);
    let mut wire = Wire::serve_with_priority(&budget, move |router| {
        router.request::<HeldText, _>(move |state, params: Value| {
            let file = params["uri"]
                .as_str()
                .and_then(|uri| uri::to_path(&gen_lsp_types::Uri(uri.to_owned())))
                .and_then(|path| state.workspace.vfs.lookup(&path));
            // Sixteen jobs hold the revision with the request's run.
            for _ in 0..MAX_OUTSTANDING_SNAPSHOTS {
                let started = started.clone();
                executor::spawn_job(
                    state,
                    "held",
                    vlie_lsp_scheduling::revisions::Reruns::NEVER,
                    move |db| hold_until_cancelled(db, &started),
                );
            }
            // The request's run holds only the opened revision, so the
            // run after the edit answers whether the write cancelled it
            // on a thread or dropped it before a thread took it.
            let started = started.clone();
            executor::on_snapshot::<HeldText, _, _>(state, None, move |db| {
                let source = db.lookup_file(file?)?;
                let text = source.content(db).to_string();
                if text == OPENED {
                    hold_until_cancelled(db, &started);
                }
                Some(text)
            })
        });
    });
    // Platform loading can invalidate held snapshots independently of the edit.
    wire.initialize_full(json!({})).await;
    let uri = "file:///held/A.java";
    wire.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri, "languageId": "java", "version": 1, "text": OPENED
            }
        }),
    )
    .await;
    // The open's usage collection ends in an internal change, which a
    // request it overlaps answers with `ContentModified` (REQ-9817).
    wire.wait_for_usage_collection().await;
    wire.send(
    json!({"jsonrpc": "2.0", "id": 7, "method": "test/heldText", "params": {"uri": uri}}),
)
.await;
    // Every run took its snapshot when the request was handled, before
    // the edit below, whether or not an analysis thread has started it:
    // any queued run still holds a snapshot. One run holding a thread
    // is enough to know the runs are live; none returns before the write
    // cancels it.
    holding
        .recv_timeout(Duration::from_secs(30))
        .expect("a run holds its snapshot");
    wire.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "class B {}"}]
        }),
    )
    .await;
    let answered = wire.response(7).await;
    assert_eq!(answered["result"], "class B {}", "{answered}");
    // The log names the update and the budget's 32 permits; the
    // numbers it gives are checked where they are known exactly.
    let logged = |text: &str| {
        text.contains("database snapshots were live at a document change")
            && text.contains("of 32 background permits taken")
    };
    assert!(
        wire.seen()
            .iter()
            .any(|m| m["method"] == "window/logMessage"
                && m["params"]["message"].as_str().is_some_and(logged)),
        "the breach is logged with the update that found it: {:?}",
        wire.seen()
    );
}

/// REQ-1031: even below `MAX_OUTSTANDING_SNAPSHOTS`, a snapshot handed to
/// an analysis worker thread is cancelled by a main-loop write so the
/// writer never blocks on a same-thread handle and completes once the
/// worker unwinds and drops its snapshot.
#[tokio::test]
async fn main_loop_write_cancels_in_flight_worker_snapshot_below_limit() {
    use salsa::Database as _;
    use vlie_core::{FileId, Language};
    use vlie_salsa::{Durability, VfsChange, apply_vfs_changes};

    let (client, _wire) = Wire::capture();
    let mut state = ServerState::new(client);
    let file = FileId::new(1);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            file,
            "class A {}".into(),
            Language::Java,
            "/w/A.java".into(),
            Durability::LOW,
        )],
    );

    let claim = state.workspace.snapshots.hand_off(state.snapshot());
    let (entered_tx, entered_rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let snap = claim
            .take()
            .expect("single snapshot below limit is claimed");
        entered_tx.send(()).unwrap();
        loop {
            if let Err(cancelled) =
                salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                    snap.unwind_if_revision_cancelled();
                }))
            {
                drop(snap);
                return cancelled;
            }
            std::thread::yield_now();
        }
    });

    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("worker claimed snapshot");
    assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
    assert!(
        state
            .guard_snapshots(Update::Document, Instant::now())
            .is_none(),
        "single snapshot stays below MAX_OUTSTANDING_SNAPSHOTS"
    );

    // Main-loop write must cancel the worker snapshot and complete cleanly.
    state.before_db_mutation(Update::Document);
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::modify(
            file,
            "class A { int x; }".into(),
            Durability::LOW,
        )],
    );
    let cancelled = worker.join().expect("worker joined cleanly");
    assert!(matches!(cancelled, vlie_salsa::Cancelled::PendingWrite));
    assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
}
