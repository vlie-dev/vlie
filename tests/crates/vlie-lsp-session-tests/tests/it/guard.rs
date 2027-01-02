// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot-guard integration tests over the session boundary.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use serde_json::{Value, json};
use vlie_core::{FileId, Language};
use vlie_lsp_protocol::uri;
use vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS;
use vlie_lsp_session::{executor, guard::Update, server::ServerState, window};
use vlie_salsa::{AvailabilityLevel, Durability, VfsChange, apply_vfs_changes};

use crate::support::state::closed_state;
use crate::support::wire::{ServeWire as _, Wire, hold_until_cancelled};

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
    let scheduler = vlie_runtime::scheduler::Scheduler::new(5, 8).unwrap();
    let budget = vlie_lsp_scheduling::priority::PriorityLayer::shared(&scheduler).budget();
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
        "17 database snapshots were live at a disk change (limit 16, 5 of 8 background \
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
        let breach = state.guard_snapshots(Update::Document, t0 + Duration::from_secs(seconds));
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
    let budget = 2 * MAX_OUTSTANDING_SNAPSHOTS;
    let mut wire = Wire::serve_with_background(budget, move |router| {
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
            if let Err(cancelled) = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                snap.unwind_if_revision_cancelled();
            })) {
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

/// Every `Update` variant formats its distinct breach message and advances
/// `db_mutations` by one when `before_db_mutation` runs.
#[tokio::test]
async fn before_db_mutation_describes_every_update_variant_and_counts_mutations() {
    let variants = [
        (Update::Document, "a document change"),
        (Update::DocumentEdit, "a document change"),
        (Update::Disk, "a disk change"),
        (Update::Index, "an index install"),
        (Update::Classpath, "a classpath install"),
        (Update::Configuration, "a configuration change"),
        (Update::Reload, "a reload"),
        (Update::UsageCounts, "a usage count update"),
        (Update::Sweep, "a memo sweep"),
    ];
    for (update, description) in variants {
        let (client, mut wire) = Wire::capture();
        let mut state = ServerState::new(client);
        let held: Vec<_> = (0..=MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        assert_eq!(state.workspace.db_mutations, 0);
        state.before_db_mutation(update);
        assert_eq!(state.workspace.db_mutations, 1, "{update:?}");
        let logged = wire.next().await;
        let expected = format!(
            "17 database snapshots were live at {description} (limit 16): \
             released 0 queued for analysis and cancelled the 17 claimed"
        );
        assert_eq!(logged["params"]["message"], expected, "{update:?}");
        drop(held);
    }
}

/// `before_db_mutation` / `record_db_mutation` counts every mutation in
/// `db_mutations` (including `Sweep` and `UsageCounts`) while invalidating
/// `DiagnosticCache` differently across `Sweep` / `UsageCounts` (untouched),
/// `DocumentEdit` (generation bumped, cached files kept), and structural or
/// multi-file updates (`Document`, `Disk`, `Index`, `Classpath`,
/// `Configuration`, `Reload`, which clear all retained reports).
#[test]
fn before_db_mutation_invalidates_diagnostic_cache_by_update_variant() {
    let mut state = closed_state();
    let file = FileId::new(0);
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
    state
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    let level = state.workspace.db.availability();

    let seed = |state: &ServerState| {
        let report = vlie_analysis::UnitReport {
            unit: state.workspace.db.lookup_file(file).unwrap(),
            diagnostics: Arc::from([]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        let (id, prepared) = vlie_ide_diagnostic_reports::DiagnosticCache::prepare_report(
            &state.workspace.db,
            &report,
        );
        state
            .workspace
            .diagnostics
            .lock()
            .insert_prepared(id, prepared, level);
    };

    seed(&state);
    let gen0 = state.workspace.diagnostics.lock().generation();
    let mut expected_mutations = 0u64;

    for non_invalidating in [Update::Sweep, Update::UsageCounts] {
        state.before_db_mutation(non_invalidating);
        expected_mutations += 1;
        assert_eq!(state.workspace.db_mutations, expected_mutations);
        let cache = state.workspace.diagnostics.lock();
        assert!(!cache.is_empty(), "{non_invalidating:?} must keep cache");
        assert_eq!(cache.generation(), gen0, "{non_invalidating:?}");
    }

    // `DocumentEdit` bumps generation so stale concurrent readers cannot write
    // back, while preserving cached entries for untouched files.
    state.before_db_mutation(Update::DocumentEdit);
    expected_mutations += 1;
    assert_eq!(state.workspace.db_mutations, expected_mutations);
    {
        let cache = state.workspace.diagnostics.lock();
        assert!(
            !cache.is_empty(),
            "DocumentEdit must keep untouched reports"
        );
        assert_eq!(cache.generation(), gen0 + 1);
    }

    for clearing in [
        Update::Document,
        Update::Disk,
        Update::Index,
        Update::Classpath,
        Update::Configuration,
        Update::Reload,
    ] {
        seed(&state);
        assert!(!state.workspace.diagnostics.lock().is_empty());
        let before_gen = state.workspace.diagnostics.lock().generation();
        state.before_db_mutation(clearing);
        expected_mutations += 1;
        assert_eq!(state.workspace.db_mutations, expected_mutations);
        let cache = state.workspace.diagnostics.lock();
        assert!(cache.is_empty(), "{clearing:?} must clear cache");
        assert_eq!(cache.generation(), before_gen + 1, "{clearing:?}");
    }
}

/// Breaches spaced across the 60-second sliding window evict expired entries
/// and emit a `window/showMessage` popup only when three breaches fall within
/// 60 seconds and at least 60 seconds have elapsed since the previous popup.
#[tokio::test]
async fn sliding_sixty_second_breach_window_evicts_old_breaches_and_throttles_popups() {
    let (client, mut wire) = Wire::capture();
    let mut state = ServerState::new(client);
    let held: Vec<_> = (0..=MAX_OUTSTANDING_SNAPSHOTS)
        .map(|_| state.snapshot())
        .collect();
    let t0 = Instant::now();

    // At 0s and 25s: 1 and 2 breaches in window -> no user warning.
    let b1 = state.guard_snapshots(Update::DocumentEdit, t0).unwrap();
    assert_eq!((b1.breaches_in_window, b1.warn_user), (1, false));
    let b2 = state
        .guard_snapshots(Update::DocumentEdit, t0 + Duration::from_secs(25))
        .unwrap();
    assert_eq!((b2.breaches_in_window, b2.warn_user), (2, false));

    // At 65s: the 0s breach expired (>60s old), leaving only [25s, 65s] -> still 2!
    let b3 = state
        .guard_snapshots(Update::Configuration, t0 + Duration::from_secs(65))
        .unwrap();
    assert_eq!((b3.breaches_in_window, b3.warn_user), (2, false));

    // At 70s: [25s, 65s, 70s] are all within 60s -> 3rd breach warns user!
    let b4 = state
        .guard_snapshots(Update::Reload, t0 + Duration::from_secs(70))
        .unwrap();
    assert_eq!((b4.breaches_in_window, b4.warn_user), (3, true));

    // At 120s (<60s after the 70s warning): [65s, 70s, 120s] has 3 breaches,
    // but popup is throttled until 70s + 60s = 130s.
    let b5 = state
        .guard_snapshots(Update::Sweep, t0 + Duration::from_secs(120))
        .unwrap();
    assert_eq!((b5.breaches_in_window, b5.warn_user), (3, false));

    // At 130s (exactly 60s after the 70s warning): [70s, 120s, 130s] -> warns again!
    let b6 = state
        .guard_snapshots(Update::Disk, t0 + Duration::from_secs(130))
        .unwrap();
    assert_eq!((b6.breaches_in_window, b6.warn_user), (3, true));

    window::log_warning(&state.client, "done");
    let mut popups = Vec::new();
    loop {
        let msg = wire.next().await;
        if msg["params"]["message"] == "done" {
            break;
        }
        if msg["method"] == "window/showMessage" {
            popups.push(msg["params"]["message"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(popups.len(), 2);
    assert!(popups.iter().all(|m| m.contains("3 times in 60 seconds")));
    drop(held);
}
