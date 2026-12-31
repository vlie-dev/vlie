// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use gen_lsp_types::{DidOpenTextDocumentParams, TextDocumentItem};
use parking_lot::Mutex;
use vlie_common::FileId;

use super::*;
use crate::uri;

/// Open `SOURCES` and return their files, in order.
fn open_sources(state: &mut ServerState) -> Vec<FileId> {
    SOURCES
        .iter()
        .map(|(path, text)| {
            state.did_open(DidOpenTextDocumentParams {
                text_document: TextDocumentItem {
                    uri: uri::from_path(Path::new(path)),
                    language_id: gen_lsp_types::LanguageKind::Java,
                    version: 1,
                    text: (*text).to_owned(),
                },
            });
            state.open_document(Path::new(path)).unwrap().file
        })
        .collect()
}

/// Analyze `files`, as requests would.
fn analyze(db: &VlieDatabase, files: &[FileId]) -> Vec<Vec<String>> {
    files
        .iter()
        .map(|&file| {
            let source = db.lookup_file(file).unwrap();
            vlie_analysis::all_diagnostics(db, source)
                .iter()
                .map(|d| format!("{d:?}"))
                .collect()
        })
        .collect()
}

/// The query events a database with logs recorded.
pub(crate) type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// Give `state` a database that logs the queries it runs, with the
/// same inputs, and return its log.
pub(crate) fn log_queries(state: &mut ServerState) -> Logs {
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    rebuild_into(state, VlieDatabase::with_logs(logs.clone()));
    logs
}

/// How many full parses `logs` recorded since the last call. Salsa's
/// memory report counts an evicted memo as a memo, because eviction
/// drops the value and keeps the dependencies, so a recomputed parse is
/// what shows the value went. The log is the test's own database's,
/// so a test running beside it parses nothing into it.
pub(crate) fn full_parses(logs: &Logs) -> usize {
    let mut guard = logs.lock();
    let ran = guard.replace(Vec::new()).unwrap();
    ran.iter()
        .filter(|event| event.contains("full_cst("))
        .count()
}

/// REQ-1831: cold workspace indexes execute no full parse queries.
#[test]
fn workspace_indexing_runs_no_full_parses() {
    use vlie_salsa::{Language, TestDb};

    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(logs.clone());
    let files = db.load_fixture(
        "// ===== file: app/p/A.java =====\n\
         package p; public class A { int f() { return 1; } }\n\
         // ===== file: app/p/K.kt =====\n\
         package p; class K { fun f() = object { fun g() { } } }\n\
         // ===== file: app/script.kts =====\n\
         val scriptValue = 1\n\
         // ===== file: app/module-info.java =====\n\
         module app { requires java.logging; exports p; }\n",
        Language::Java,
    );
    db.seal_workspace();
    assert_eq!(files.len(), 4);
    for (file, word) in files.into_iter().zip(["A", "K", "scriptValue", "app"]) {
        vlie_def::queries::item_tree(db.db(), file);
        vlie_service::file_declaration_hash(db.db(), file);
        assert!(vlie_service::file_word_filter(db.db(), file).may_contain(word));
    }
    let graph = vlie_analysis::module_graph::module_graph(db.db());
    assert_eq!(graph.modules.len(), 1);
    let module = &graph.modules[0];
    assert_eq!(module.name, "app");
    assert!(module.requires.iter().any(|r| r.name == "java.logging"));
    assert!(module.exports.iter().any(|e| e.package == "p"));
    assert!(module.packages.iter().any(|p| p == "p"));
    assert_eq!(full_parses(&logs), 0);
}

const SOURCES: [(&str, &str); 3] = [
    ("/w/A.java", "class A { int m() { return 1; } }\n"),
    ("/w/B.java", "class B { int m() { return new A().m(); } }\n"),
    ("/w/C.java", "class C { String m() { return \"c\"; } }\n"),
];

/// SPC-0260, REQ-4016: the soft flush leaves each LRU-bounded query one
/// value, so the next request parses every other file again, and the
/// restored capacities keep what it computes.
#[tokio::test]
async fn the_soft_flush_keeps_one_value_per_bounded_query() {
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    let logs = log_queries(&mut state);
    let before = analyze(&state.workspace.db, &files);
    full_parses(&logs);
    assert_eq!(analyze(&state.workspace.db, &files), before);
    assert_eq!(full_parses(&logs), 0, "a warm request parsed again");
    flush(&mut state);
    assert_eq!(analyze(&state.workspace.db, &files), before);
    assert_eq!(full_parses(&logs), files.len() - 1);
    assert_eq!(analyze(&state.workspace.db, &files), before);
    assert_eq!(
        full_parses(&logs),
        0,
        "the restored capacities kept nothing"
    );
}

/// REQ-9897, SPC-0260: the server's flush restores the user's
/// `[analysis] diet_trees` cap, not the budget's, so a cap of one tree
/// keeps one diet tree between flushes.
#[tokio::test]
async fn the_flush_restores_the_diet_tree_cap() {
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    let logs = log_queries(&mut state);
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[analysis]\ndiet_trees = 1\nmemo_scale = 3\nmemory_limit = 0\n",
    )
    .unwrap();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    assert_eq!(state.workspace.idle.memory_limit, 0);
    assert_eq!(state.workspace.idle.budget, budget(Some(3)));
    flush(&mut state);
    let diet = |logs: &Logs| {
        let mut guard = logs.lock();
        let ran = guard.replace(Vec::new()).unwrap();
        ran.iter().filter(|e| e.contains("diet_cst(")).count()
    };
    for &file in &files {
        let source = state.workspace.db.lookup_file(file).unwrap();
        vlie_parser::queries::diet_cst(&state.workspace.db, source);
    }
    diet(&logs);
    state.workspace.db.gc_sweep();
    for &file in &files {
        let source = state.workspace.db.lookup_file(file).unwrap();
        vlie_parser::queries::diet_cst(&state.workspace.db, source);
    }
    assert_eq!(
        diet(&logs),
        files.len() - 1,
        "the cap of one tree held more"
    );
}

/// ADR-0871: a rebuilt database keeps every file id and an unsaved
/// document's text, and answers diagnostics and hover as before.
#[tokio::test]
async fn a_rebuild_answers_as_before_with_an_unsaved_document() {
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    let before = analyze(&state.workspace.db, &files);
    let file = files[1];
    // The `A` of `new A()` in `B.java`.
    let hover = |db: &VlieDatabase| {
        let source = db.lookup_file(file).unwrap();
        vlie_service::hover(db, source, rowan::TextSize::from(31)).map(|h| format!("{h:?}"))
    };
    let hover_before = hover(&state.workspace.db);
    rebuild(&mut state);
    assert_eq!(analyze(&state.workspace.db, &files), before);
    assert_eq!(hover(&state.workspace.db), hover_before);
    let source = state.workspace.db.lookup_file(file).unwrap();
    assert_eq!(&**source.content(&state.workspace.db), SOURCES[1].1);
}

/// The diagnostic configurations remain available in the rebuilt database.
#[tokio::test]
async fn a_rebuild_makes_the_diagnostic_configuration_again() {
    let mut state = ServerState::for_test();
    let root = tempfile::TempDir::new().unwrap();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    let before = state.workspace.db.diagnostics_config().unwrap();
    let enabled = before.lint_enabled(&state.workspace.db);
    let disabled = before.disabled_rules(&state.workspace.db).clone();
    rebuild(&mut state);
    // The old handle names an input the new database doesn't hold, so
    // reading it there fails; the new one reads as the old one did.
    let after = state
        .workspace
        .db
        .diagnostics_config()
        .expect("the configuration was dropped");
    assert_eq!(after.lint_enabled(&state.workspace.db), enabled);
    assert_eq!(after.disabled_rules(&state.workspace.db), &disabled);
}

/// A rebuild that leaves the server over its limit is not repeated each
/// quiet period, but one that brings it under is, as soon as memory
/// passes the limit again.
#[test]
fn a_rebuild_that_cannot_reach_the_limit_waits_for_growth() {
    let mut idle = Idle {
        memory_limit: 100,
        ..Idle::default()
    };
    assert!(idle.memory_pressure(120 << 20));
    idle.rebuilt(Some(110 << 20));
    idle.active(Instant::now());
    assert!(!idle.memory_pressure(120 << 20));
    assert!(!idle.memory_pressure(122 << 20));
    assert!(idle.memory_pressure(123 << 20));
    idle.rebuilt(Some(80 << 20));
    assert!(idle.memory_pressure(101 << 20));
    idle.rebuilt(Some(120 << 20));
    assert!(!idle.memory_pressure(90 << 20));
    assert!(idle.memory_pressure(101 << 20));
}

#[test]
fn default_pressure_triggers_before_the_server_memory_budget() {
    let mut idle = Idle::default();
    assert!(!idle.memory_pressure(1907 << 20));
    assert!(idle.memory_pressure(1_999_999_999));
}

#[tokio::test]
async fn closed_file_pressure_rebuilds_only_with_a_nonzero_limit() {
    if vlie_common::memory::current_rss().is_none_or(|rss| rss <= 1 << 20) {
        return;
    }
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    // Simulate closed buffers while keeping the test inputs in Salsa.
    state.open.clear();
    state.workspace.overlays = Default::default();
    let logs = log_queries(&mut state);
    let root = tempfile::tempdir().unwrap();
    for limit in [0, 1] {
        std::fs::write(
            root.path().join(".vlie.toml"),
            format!("[analysis]\nmemory_limit = {limit}\n"),
        )
        .unwrap();
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        state.workspace.idle.active(Instant::now());
        let later = state.workspace.idle.quiet_since + FLUSH_AFTER;
        assert_eq!(tick(&mut state, later), Some(Action::Flush));
        let _ = full_parses(&logs);
        analyze(&state.workspace.db, &files);
        // The replacement database has no event logger.
        assert_eq!(full_parses(&logs) > 0, limit == 0);
    }
}

/// An idle action waits until every request and background job drops its snapshot.
#[tokio::test]
async fn an_idle_tick_waits_for_every_snapshot() {
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    // Simulate closed buffers while keeping the test inputs in Salsa.
    state.open.clear();
    state.workspace.overlays = Default::default();
    // Wait for the immediate `did_open` publish jobs to release their
    // snapshots before testing the idle tick's own snapshot check.
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("did_open publish snapshots settled");
    let later = state.workspace.idle.quiet_since + FLUSH_AFTER;
    let snapshot = state.snapshot();
    assert_eq!(tick(&mut state, later), None);
    drop(snapshot);

    // A background job holds its snapshot on a thread of its own.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let job_snapshot = state.snapshot();
    let job = std::thread::spawn(move || {
        wait.recv().unwrap();
        analyze(&job_snapshot, &files)
    });
    assert_eq!(tick(&mut state, later), None);
    go.send(()).unwrap();
    let analyzed = job.join().expect("the job's snapshot was cancelled");
    assert_eq!(analyzed.len(), SOURCES.len());

    assert_eq!(tick(&mut state, later), Some(Action::Flush));
    assert_eq!(tick(&mut state, later), None, "a quiet period flushes once");
}

/// ADR-0871: a sync in flight holds the idle actions back, because its
/// end indexes the workspace again.
#[tokio::test]
async fn an_idle_tick_waits_for_a_sync() {
    let mut state = ServerState::for_test();
    let later = state.workspace.idle.quiet_since + FLUSH_AFTER;
    state.syncs.start(std::path::Path::new("/w"));
    assert_eq!(tick(&mut state, later), None);
}

#[test]
fn an_idle_tick_leaves_the_shutdown_flush_alone() {
    let mut state = ServerState::for_test();
    state.shutting_down = true;
    state.workspace.idle.purge_due = true;
    let later = state.workspace.idle.quiet_since + FLUSH_AFTER;
    assert_eq!(tick(&mut state, later), None);
    assert!(!state.workspace.idle.done.contains(&Action::Flush));
    assert!(state.workspace.idle.purge_due);
}

/// SPC-0260: an open document turns the flush into a sweep after 30
/// seconds, and five quiet minutes measure the database.
#[test]
fn the_quiet_period_picks_the_action() {
    let mut idle = Idle::default();
    let at = |secs| idle.quiet_since + Duration::from_secs(secs);
    let (one, two, thirty, five_minutes) = (at(1), at(2), at(30), at(300));
    assert_eq!(idle.due(one, false), None);
    assert_eq!(idle.due(two, false), Some(Action::Flush));
    assert_eq!(idle.due(two, true), None);
    assert_eq!(idle.due(thirty, true), Some(Action::Sweep));
    idle.done.insert(Action::Sweep);
    assert_eq!(idle.due(five_minutes, true), Some(Action::Measure));
}

/// ADR-0871: a quiet period whose first free tick comes after five
/// minutes still flushes, on the tick before it measures, and once it
/// measured nothing more comes due until the client acts.
#[test]
fn a_late_first_tick_runs_the_lower_tier_first() {
    let mut idle = Idle::default();
    let late = idle.quiet_since + MEASURE_AFTER;
    assert_eq!(idle.due(late, false), Some(Action::Flush));
    idle.done.insert(Action::Flush);
    assert!(!idle.finished());
    assert_eq!(idle.due(late, false), Some(Action::Measure));
    idle.done.insert(Action::Measure);
    assert!(idle.finished());
    assert_eq!(idle.due(late, false), None);
    idle.active(late);
    assert!(!idle.finished());
}

/// ADR-0871: the ticker parks once a quiet period ran its last action,
/// and the client's next message wakes it.
#[tokio::test]
async fn the_ticker_parks_until_the_client_acts() {
    let mut state = ServerState::for_test();
    let later = state.workspace.idle.quiet_since + MEASURE_AFTER;
    assert_eq!(tick(&mut state, later), Some(Action::Flush));
    assert!(!state.workspace.idle.parked.load(Ordering::Acquire));
    assert_eq!(tick(&mut state, later), Some(Action::Measure));
    assert!(state.workspace.idle.parked.load(Ordering::Acquire));
    activity(&mut state, "textDocument/hover");
    assert!(!state.workspace.idle.parked.load(Ordering::Acquire));
    tokio::time::timeout(Duration::from_secs(1), state.workspace.idle.wake.notified())
        .await
        .expect("the activity didn't wake the ticker");
}

/// ADR-0871: a cancellation, progress and trace messages and a
/// watched-file change leave the quiet period running; a request, an
/// edit and a workspace diagnostic pull start a new one.
#[test]
fn background_messages_are_no_activity() {
    for method in [
        "$/cancelRequest",
        "$/setTrace",
        "$/progress",
        "window/workDoneProgress/cancel",
        "workspace/didChangeWatchedFiles",
    ] {
        assert!(!is_activity(method), "{method} restarted the quiet period");
    }
    for method in [
        "textDocument/hover",
        "textDocument/didChange",
        "workspace/diagnostic",
        "workspace/didChangeConfiguration",
    ] {
        assert!(
            is_activity(method),
            "{method} left the quiet period running"
        );
    }
}

/// REQ-4014: every 64th edit sweeps.
#[test]
fn every_sixty_fourth_edit_sweeps() {
    let mut idle = Idle::default();
    let sweeps = (0..128).filter(|_| idle.edited()).count();
    assert_eq!(sweeps, 2);
}

/// REQ-9897: idle flush and database rebuild clear the retained
/// `DiagnosticCache` so closed-file reports do not persist past memory
/// reclamation.
#[tokio::test]
async fn flush_and_rebuild_clear_retained_diagnostic_cache() {
    let mut state = ServerState::for_test();
    let files = open_sources(&mut state);
    state
        .workspace
        .db
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    let level = state.workspace.db.availability();
    let seed = |state: &ServerState| {
        let report = vlie_analysis::UnitReport {
            unit: state.workspace.db.lookup_file(files[0]).unwrap(),
            diagnostics: Arc::from([]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        let (id, prepared) = vlie_service::diagnostics::DiagnosticCache::prepare_report(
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
    assert!(!state.workspace.diagnostics.lock().is_empty());
    flush(&mut state);
    assert!(state.workspace.diagnostics.lock().is_empty());

    seed(&state);
    assert!(!state.workspace.diagnostics.lock().is_empty());
    rebuild(&mut state);
    assert!(state.workspace.diagnostics.lock().is_empty());
}

/// Spawn this exact test in a fresh child process so process-global
/// allocator purge hooks stay isolated. Returns `true` in the child.
fn in_isolated_purge_child(env_var: &str, test_name: &str) -> bool {
    if std::env::var_os(env_var).is_some() {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test_name])
        .env(env_var, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "child failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// Wait until every worker in `scheduler` has completed any broadcast work
/// already enqueued by `purge_workers()`.
///
/// Runs two consecutive full-worker barrier rounds: a worker that had already
/// checked its local broadcast queue before `purge_workers()` ran can execute
/// a Round 1 injected barrier task first, after which it returns to Rayon's
/// work loop and drains its local broadcast queue before picking up its
/// Round 2 injected barrier task.
async fn drain_workers(scheduler: &vlie_common::scheduler::Scheduler) {
    let workers = scheduler.threads();
    for _ in 0..2 {
        let barrier = Arc::new(std::sync::Barrier::new(workers));
        let tasks: Vec<_> = (0..workers)
            .map(|_| {
                let barrier = barrier.clone();
                scheduler.submit(vlie_common::scheduler::Lane::Interactive, move || {
                    barrier.wait();
                })
            })
            .collect();
        for task in tasks {
            task.await.unwrap().unwrap();
        }
    }
}

/// REQ-4014, SPC-0260: edits 1..63 do not schedule a purge, edit 64 marks a
/// purge due without purging inline, and the next tick runs one writer+worker
/// purge round even with an outstanding snapshot or an unavailable background
/// permit for a due idle action, resetting cleanly for the next 64-edit cycle.
#[tokio::test]
async fn periodic_edit_sweep_purges_writer_and_workers_on_sixty_fourth_edit() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    if !in_isolated_purge_child(
        "VLIE_TEST_IDLE_EDIT_PURGE",
        "idle::tests::periodic_edit_sweep_purges_writer_and_workers_on_sixty_fourth_edit",
    ) {
        return;
    }

    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_common::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    let scheduler = vlie_common::scheduler::Scheduler::new(2, 1).unwrap();
    let workers = scheduler.threads();
    let round = 1 + workers;
    let mut state = ServerState::for_test();
    let _entered = scheduler.enter(vlie_common::scheduler::Lane::Interactive);
    let now = state.workspace.idle.quiet_since;

    // Edits 1..63 neither purge inline nor mark a purge due for the next tick.
    for _ in 0..(EDITS_PER_SWEEP - 1) {
        edited(&mut state);
    }
    assert_eq!(tick(&mut state, now), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 0);

    // Edit 64 sweeps without purging inline.
    edited(&mut state);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 0);

    // Cycle 1: the next tick runs the deferred allocator purge even while a
    // snapshot is outstanding (`busy(state) == true`), without cancelling it.
    let snapshot = state.snapshot();
    assert!(busy(&state));
    assert_eq!(tick(&mut state, now), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), round);
    drop(snapshot);

    // Subsequent ticks do not repeat the purge until another 64 edits land.
    assert_eq!(tick(&mut state, now), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), round);

    // Cycle 2: another 63 edits do not schedule a purge; the 64th does.
    for _ in 0..(EDITS_PER_SWEEP - 1) {
        edited(&mut state);
    }
    assert_eq!(tick(&mut state, now), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), round);

    edited(&mut state);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), round);

    // Even when a quiet-period database action (`Action::Flush`) is due and
    // no background permit is available, the tick skips the database action
    // and still executes the deferred allocator purge.
    let (bg_pool, bg_slots) = scheduler.background();
    let held_permits: Vec<_> = (0..bg_slots)
        .map(|_| bg_pool.clone().try_acquire_owned().unwrap())
        .collect();
    let due_flush = state.workspace.idle.quiet_since + FLUSH_AFTER;
    assert_eq!(tick(&mut state, due_flush), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 2 * round);
    assert!(!state.workspace.idle.done.contains(&Action::Flush));

    // Once a background permit is free again, the skipped flush runs on the
    // next tick: `flush_memos` purges the executing worker once, and `tick`
    // then purges the main loop and broadcasts to all workers.
    drop(held_permits);
    assert_eq!(tick(&mut state, due_flush), Some(Action::Flush));
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 3 * round + 1);
}

/// REQ-4014, SPC-0260: a 30-second quiet sweep with an open document
/// purges writer and worker heaps so read-only sessions reclaim memory.
#[tokio::test]
async fn quiet_open_document_sweep_purges_writer_and_workers() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    if !in_isolated_purge_child(
        "VLIE_TEST_IDLE_SWEEP_PURGE",
        "idle::tests::quiet_open_document_sweep_purges_writer_and_workers",
    ) {
        return;
    }

    let mut state = ServerState::for_test();
    let _files = open_sources(&mut state);
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("did_open publish snapshots settled");

    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_common::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    let scheduler = vlie_common::scheduler::Scheduler::new(2, 1).unwrap();
    let workers = scheduler.threads();
    let _entered = scheduler.enter(vlie_common::scheduler::Lane::Interactive);

    let later = state.workspace.idle.quiet_since + SWEEP_AFTER;
    assert_eq!(tick(&mut state, later), Some(Action::Sweep));
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 1 + workers);

    assert_eq!(tick(&mut state, later), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 1 + workers);
}
