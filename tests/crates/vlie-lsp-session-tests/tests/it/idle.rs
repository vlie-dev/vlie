// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gen_lsp_types::{DidOpenTextDocumentParams, TextDocumentItem};
use parking_lot::Mutex;
use vlie_core::config_defaults::{MEMO_SCALE, MEMORY_LIMIT_MIB};
use vlie_core::{FileId, MemoBudget};
use vlie_lsp_delivery::window::Progress;
use vlie_lsp_memory::Action;
use vlie_lsp_protocol::uri;
use vlie_lsp_session::idle::{
    activity, busy, command_activity, edited, flush, rebuild, rebuild_into, size_memos, tick,
};
use vlie_lsp_session::server::ServerState;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::lsp::Wire;

use crate::support::state::{Logs, closed_state, full_parses, log_queries, tick_again};

// Contract timing of the writer's idle state machine.
const EDITS_PER_SWEEP: u32 = 64;
const FLUSH_AFTER: Duration = Duration::from_secs(2);
const SWEEP_AFTER: Duration = Duration::from_secs(30);
const MEASURE_AFTER: Duration = Duration::from_secs(300);

/// Start a quiet period, and return when it began.
fn quiet_from_now(state: &mut ServerState) -> Instant {
    let now = Instant::now();
    state.workspace.idle.active(now);
    now
}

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
        vlie_item_tree::queries::item_tree(db.db(), file);
        vlie_ide_invalidation::file_declaration_hash(db.db(), file);
        assert!(vlie_source_index::word_filter::file_word_filter(db.db(), file).may_contain(word));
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
    let mut state = closed_state();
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
    let mut state = closed_state();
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
    assert_eq!(state.workspace.idle.limit_bytes(), None);
    assert_eq!(
        state.workspace.idle.memo_budget(),
        MemoBudget::Restore {
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            scale: 3
        }
    );
    flush(&mut state);
    let diet = |logs: &Logs| {
        let mut guard = logs.lock();
        let ran = guard.replace(Vec::new()).unwrap();
        ran.iter().filter(|e| e.contains("diet_cst(")).count()
    };
    for &file in &files {
        let source = state.workspace.db.lookup_file(file).unwrap();
        vlie_parse_queries::queries::diet_cst(&state.workspace.db, source);
    }
    diet(&logs);
    state.workspace.db.gc_sweep();
    for &file in &files {
        let source = state.workspace.db.lookup_file(file).unwrap();
        vlie_parse_queries::queries::diet_cst(&state.workspace.db, source);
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
    let mut state = closed_state();
    let files = open_sources(&mut state);
    let before = analyze(&state.workspace.db, &files);
    let file = files[1];
    // The `A` of `new A()` in `B.java`.
    let hover = |db: &VlieDatabase| {
        let source = db.lookup_file(file).unwrap();
        vlie_ide_declaration_rendering::hover(db, source, rowan::TextSize::from(31))
            .map(|h| format!("{h:?}"))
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
    let mut state = closed_state();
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

#[tokio::test]
async fn closed_file_pressure_rebuilds_only_with_a_nonzero_limit() {
    if vlie_runtime::memory::current_rss().is_none_or(|rss| rss <= 1 << 20) {
        return;
    }
    let mut state = closed_state();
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
        let later = quiet_from_now(&mut state) + FLUSH_AFTER;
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
    let mut state = closed_state();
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
    let later = quiet_from_now(&mut state) + FLUSH_AFTER;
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
    let mut state = closed_state();
    let later = quiet_from_now(&mut state) + FLUSH_AFTER;
    state.syncs.start(std::path::Path::new("/w"));
    assert_eq!(tick(&mut state, later), None);
}

#[test]
fn an_idle_tick_leaves_the_shutdown_flush_alone() {
    let mut state = closed_state();
    state.shutting_down = true;
    for _ in 0..EDITS_PER_SWEEP {
        state.workspace.idle.edited();
    }
    let later = quiet_from_now(&mut state) + FLUSH_AFTER;
    assert_eq!(tick(&mut state, later), None);
    assert_eq!(state.workspace.idle.due(later, false), Some(Action::Flush));
    assert!(state.workspace.idle.take_purge());
}

/// SPC-0260: the last idle action of a quiet period parks the ticker, and
/// the client's next request or the 64th edit starts it again.
#[tokio::test(start_paused = true)]
async fn the_ticker_parks_until_the_client_acts() {
    let (client, mut ticks, _wire) = Wire::capture_events();
    let mut state = ServerState::new(client);
    vlie_lsp_session::idle::start(&mut state);
    let later = quiet_from_now(&mut state) + MEASURE_AFTER;
    assert_eq!(tick(&mut state, later), Some(Action::Flush));
    assert!(tick_again(&mut ticks).await, "the measurement is to come");
    assert_eq!(tick(&mut state, later), Some(Action::Measure));
    assert!(!tick_again(&mut ticks).await);
    activity(&mut state, "$/setTrace");
    assert!(!tick_again(&mut ticks).await, "a trace is no activity");
    activity(&mut state, "textDocument/hover");
    assert!(tick_again(&mut ticks).await);
}

/// REQ-9897: idle flush and database rebuild clear the retained
/// `DiagnosticCache` so closed-file reports do not persist past memory
/// reclamation.
#[tokio::test]
async fn flush_and_rebuild_clear_retained_diagnostic_cache() {
    let mut state = closed_state();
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
async fn drain_workers(scheduler: &vlie_runtime::scheduler::Scheduler) {
    let workers = scheduler.threads();
    for _ in 0..2 {
        let barrier = Arc::new(std::sync::Barrier::new(workers));
        let tasks: Vec<_> = (0..workers)
            .map(|_| {
                let barrier = barrier.clone();
                scheduler.submit(vlie_runtime::scheduler::Lane::Interactive, move || {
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
        "idle::periodic_edit_sweep_purges_writer_and_workers_on_sixty_fourth_edit",
    ) {
        return;
    }

    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_runtime::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    let scheduler = vlie_runtime::scheduler::Scheduler::new(2, 1).unwrap();
    let workers = scheduler.threads();
    let round = 1 + workers;
    let mut state = closed_state();
    let _entered = scheduler.enter(vlie_runtime::scheduler::Lane::Interactive);
    let now = quiet_from_now(&mut state);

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
    let due_flush = now + FLUSH_AFTER;
    assert_eq!(tick(&mut state, due_flush), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 2 * round);
    assert_eq!(
        state.workspace.idle.due(due_flush, false),
        Some(Action::Flush)
    );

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
        "idle::quiet_open_document_sweep_purges_writer_and_workers",
    ) {
        return;
    }

    let mut state = closed_state();
    let _files = open_sources(&mut state);
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("did_open publish snapshots settled");

    static PURGES: AtomicUsize = AtomicUsize::new(0);
    vlie_runtime::memory::set_purge(|| {
        PURGES.fetch_add(1, Ordering::SeqCst);
    });

    let scheduler = vlie_runtime::scheduler::Scheduler::new(2, 1).unwrap();
    let workers = scheduler.threads();
    let _entered = scheduler.enter(vlie_runtime::scheduler::Lane::Interactive);

    let later = quiet_from_now(&mut state) + SWEEP_AFTER;
    assert_eq!(tick(&mut state, later), Some(Action::Sweep));
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 1 + workers);

    assert_eq!(tick(&mut state, later), None);
    drain_workers(&scheduler).await;
    assert_eq!(PURGES.load(Ordering::SeqCst), 1 + workers);
}

/// Non-interactive protocol noise (`$/logTrace`, `$/cancelRequest`,
/// `$/progress`, `window/workDoneProgress/cancel`,
/// `workspace/didChangeWatchedFiles`) leaves an elapsed quiet period intact,
/// whereas interactive methods and `command_activity` restart the quiet clock.
#[test]
fn activity_filters_protocol_noise_and_command_activity_restarts_quiet_clock() {
    let mut state = closed_state();
    let t0 = quiet_from_now(&mut state);
    assert_eq!(tick(&mut state, t0 + FLUSH_AFTER), Some(Action::Flush));

    for ignored in [
        "$/logTrace",
        "$/setTrace",
        "$/cancelRequest",
        "$/progress",
        "window/workDoneProgress/cancel",
        "workspace/didChangeWatchedFiles",
    ] {
        activity(&mut state, ignored);
        assert_eq!(
            tick(&mut state, Instant::now() + FLUSH_AFTER),
            None,
            "{ignored} must not reset completed quiet-period actions"
        );
    }

    for kind in ["lsp", "command"] {
        if kind == "lsp" {
            activity(&mut state, "workspace/diagnostic");
        } else {
            command_activity(&mut state);
        }
        let now = Instant::now();
        assert_eq!(tick(&mut state, now), None);
        assert_eq!(
            tick(&mut state, now + FLUSH_AFTER),
            Some(Action::Flush),
            "{kind} activity must start a fresh quiet period"
        );
    }
}

/// `busy` reports `true` independently for live snapshots, active indexing,
/// running usage collection (but not merely pending debounced collection),
/// and in-flight build syncs.
#[test]
fn busy_detects_snapshots_indexing_running_usages_and_syncs() {
    let mut state = closed_state();
    assert!(!busy(&state));

    let snapshot = state.snapshot();
    assert!(busy(&state));
    drop(snapshot);
    assert!(!busy(&state));

    state.workspace.indexing = Some(Progress::unreported(state.client.clone()));
    assert!(busy(&state));
    state.workspace.indexing = None;
    assert!(!busy(&state));

    state.workspace.usages.edited();
    assert!(!busy(&state), "pending debounce does not hold a snapshot");
    state.workspace.usages.begin();
    assert!(busy(&state));
    state.workspace.usages.finished();
    assert!(!busy(&state));

    let root = Path::new("/w");
    state.syncs.start(root);
    assert!(busy(&state));
    state.syncs.remove(root);
    assert!(!busy(&state));
}

/// `size_memos` applies `[analysis]` settings from the first workspace folder's
/// `.vlie.toml` (falling back to defaults when unconfigured), and `rebuild_into`
/// transfers inputs into a caller-supplied database while advancing the
/// storage-rebuild counter.
#[tokio::test]
async fn size_memos_and_rebuild_into_apply_custom_analysis_settings_and_advance_storage() {
    let mut state = closed_state();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    size_memos(&mut state);
    assert_eq!(
        state.workspace.idle.limit_bytes(),
        Some((MEMORY_LIMIT_MIB as u64) << 20)
    );
    assert_eq!(state.workspace.idle.diet_trees(), None);
    assert_eq!(
        state.workspace.idle.memo_budget(),
        MemoBudget::Restore {
            threads,
            scale: MEMO_SCALE
        }
    );

    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join(".vlie.toml"),
        "[analysis]\nmemo_scale = 4\nmemory_limit = 256\ndiet_trees = 2\n",
    )
    .unwrap();
    state.roots = vec![root.path().to_path_buf()];
    assert!(state.reload_project_configs(|_| true));
    size_memos(&mut state);
    assert_eq!(state.workspace.idle.limit_bytes(), Some(256 << 20));
    assert_eq!(state.workspace.idle.diet_trees(), Some(2));
    assert_eq!(
        state.workspace.idle.memo_budget(),
        MemoBudget::Restore { threads, scale: 4 }
    );

    let files = open_sources(&mut state);
    tokio::time::timeout(Duration::from_secs(5), async {
        while state.workspace.db.outstanding_snapshots() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();

    let before_version = state.snapshot_version();
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    rebuild_into(&mut state, VlieDatabase::with_logs(Arc::clone(&logs)));
    assert!(!state.snapshot_version().same_storage(before_version));
    assert_eq!(analyze(&state.workspace.db, &files).len(), SOURCES.len());
    assert_eq!(full_parses(&logs), SOURCES.len());
}
