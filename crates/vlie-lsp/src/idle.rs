// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Memory reclamation as edits accumulate and while the client is quiet
//! (ADR-0871, SPC-0260).
//!
//! Salsa evicts an LRU-bounded memo only inside a sweep on `&mut db`, and
//! never evicts an interned value or a fixpoint memo, so a server that
//! never sweeps keeps everything it ever computed. The main loop holds the
//! only `&mut` to the database, so every reclamation runs there: a sweep
//! every 64 edits, and on a tick each second the idle actions one quiet
//! period has come to, chosen by how long the client has been quiet and
//! whether a document is open. The loop also releases mapped workspace
//! pages under pressure between requests, without cancelling work.

mod flush;
mod mapped_pages;

use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use tokio::sync::Notify;
use vlie_common::MemoBudget;
use vlie_common::config_defaults::MEMORY_LIMIT_MIB;
use vlie_salsa::VlieDatabase;

use crate::guard::Update;
use crate::router::Router;
use crate::server::ServerState;

pub use self::flush::flush_memos;
use self::flush::{budget, set_capacities};
pub(crate) use self::flush::{flush, size_memos};
use self::mapped_pages::{FailedRelease, release_open_store_pages};

/// How many `didChange` notifications pass between two sweeps.
const EDITS_PER_SWEEP: u32 = 64;
/// How often the main loop checks whether the client went quiet.
const TICK: Duration = Duration::from_secs(1);
/// How long a server with no open document waits before its soft flush.
const FLUSH_AFTER: Duration = Duration::from_secs(2);
/// How long a server with an open document waits before it sweeps.
const SWEEP_AFTER: Duration = Duration::from_secs(30);
/// How long the client stays quiet before the server measures its database
/// against the ceilings and rebuilds it past one.
const MEASURE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Salsa structs past which a quiet server rebuilds its database.
const STRUCT_CEILING: usize = 250_000;
/// Memos past which a quiet server rebuilds its database.
const MEMO_CEILING: usize = 100_000;

/// Where reclamation stands in the current quiet period.
pub(crate) struct Idle {
    /// When the client last acted, as [`is_activity`] counts it.
    quiet_since: Instant,
    /// `didChange` notifications since the last edit sweep.
    edits: u32,
    /// The idle actions this quiet period already ran.
    done: FxHashSet<Action>,
    /// The capacities every LRU-bounded query has between flushes.
    budget: MemoBudget,
    /// The user's diet-tree cap, `[analysis] diet_trees`, which overrides
    /// the budget's (REQ-9897).
    diet_trees: Option<usize>,
    /// `[analysis] memory_limit`, in MiB of resident memory. Zero turns it off.
    memory_limit: usize,
    /// The latest page release, if it could not relieve pressure.
    failed_page_release: Option<FailedRelease>,
    /// Resident memory left after the last rebuild that could not bring the
    /// server under its limit, across quiet periods.
    pressure_floor: Option<u64>,
    /// Whether the ticker waits for activity, because every action of this
    /// quiet period ran.
    parked: Arc<AtomicBool>,
    /// Wakes a parked ticker.
    wake: Arc<Notify>,
    /// Idle ticking on the current leader's connection.
    ticker: Option<Ticker>,
}

impl Default for Idle {
    fn default() -> Self {
        Idle {
            quiet_since: Instant::now(),
            edits: 0,
            done: FxHashSet::default(),
            budget: budget(None),
            diet_trees: None,
            memory_limit: MEMORY_LIMIT_MIB,
            failed_page_release: None,
            pressure_floor: None,
            parked: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(Notify::new()),
            ticker: None,
        }
    }
}

/// A parked ticker must also stop when the workspace changes transport.
struct Ticker(tokio::task::JoinHandle<()>);

impl Drop for Ticker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One idle action.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    /// Lower every LRU-bounded query to one memo, sweep, restore the
    /// capacities and purge the allocator.
    Flush,
    /// Sweep at the configured capacities.
    Sweep,
    /// Measure the database, and rebuild it past a ceiling.
    Measure,
}

impl Idle {
    /// Stop ticking on a departed workspace leader's connection.
    pub(crate) fn stop_ticker(&mut self) {
        self.ticker = None;
    }

    /// The limit in bytes, or `None` when it is off.
    fn limit_bytes(&self) -> Option<u64> {
        (self.memory_limit != 0).then(|| (self.memory_limit as u64).saturating_mul(1 << 20))
    }

    /// Whether the current RSS calls for a rebuild. Past a
    /// rebuild that left the server over its limit, holding what only its
    /// inputs keep, another rebuild waits until an eighth of the limit has
    /// grown on top, because rebuilding again would drop nothing.
    fn memory_pressure(&mut self, rss: u64) -> bool {
        let Some(limit) = self.limit_bytes().filter(|&limit| rss > limit) else {
            self.pressure_floor = None;
            return false;
        };
        self.pressure_floor
            .is_none_or(|floor| rss >= floor.saturating_add(limit / 8))
    }

    /// Record the resident memory a rebuild left.
    fn rebuilt(&mut self, rss: Option<u64>) {
        self.pressure_floor = rss.filter(|&p| self.limit_bytes().is_some_and(|l| p > l));
    }

    /// The client acted at `now`, which starts a new quiet period and wakes
    /// a parked ticker.
    fn active(&mut self, now: Instant) {
        self.quiet_since = now;
        self.done.clear();
        if self.parked.swap(false, Ordering::AcqRel) {
            self.wake.notify_one();
        }
    }

    /// Count one edit, and say whether it is the one that sweeps.
    fn edited(&mut self) -> bool {
        self.edits += 1;
        if self.edits < EDITS_PER_SWEEP {
            return false;
        }
        self.edits = 0;
        true
    }

    /// The idle action due at `now` that this quiet period hasn't run yet,
    /// the earliest tier first: a period that reached `Measure` before any
    /// tick was free still flushes or sweeps, on the tick before it measures.
    fn due(&self, now: Instant, documents_open: bool) -> Option<Action> {
        let quiet = now.saturating_duration_since(self.quiet_since);
        let (first, after) = if documents_open {
            (Action::Sweep, SWEEP_AFTER)
        } else {
            (Action::Flush, FLUSH_AFTER)
        };
        [(first, after), (Action::Measure, MEASURE_AFTER)]
            .into_iter()
            .find(|(action, after)| quiet >= *after && !self.done.contains(action))
            .map(|(action, _)| action)
    }

    /// Whether no action can come due before the client acts again:
    /// `Measure` is the last tier, and it runs after the tier below it.
    fn finished(&self) -> bool {
        self.done.contains(&Action::Measure)
    }
}

/// Whether a message with `method` is the client acting, which starts a new
/// quiet period. A cancellation, a trace or progress message and a
/// watched-file change aren't: the client sends them without a person
/// waiting on an answer, and a client that sends one on a timer would
/// otherwise never let an idle action run. Every other request and
/// notification is; a workspace diagnostic pull too, because its answer
/// reads the analysis of every file, and a flush between two pulls makes
/// the next one compute the workspace again.
fn is_activity(method: &str) -> bool {
    !(method.starts_with("$/")
        || method == "window/workDoneProgress/cancel"
        || method == "workspace/didChangeWatchedFiles")
}

/// The router's hook: the client sent a request or a notification.
fn activity(state: &mut ServerState, method: &str) {
    if is_activity(method) {
        let now = Instant::now();
        state.workspace.idle.active(now);
        release_open_store_pages(state, now);
    }
}

/// A finite workspace call uses memo capacity and restarts the quiet clock.
pub(crate) fn command_activity(state: &mut ServerState) {
    activity(state, "vlie/command");
}

/// A `didChange` landed: every 64th sweeps, on the `&mut` the edit holds,
/// whose write already cancelled every snapshot (REQ-4014).
pub(crate) fn edited(state: &mut ServerState) {
    if state.workspace.idle.edited() {
        state.before_db_mutation(Update::Sweep);
        state.workspace.db.gc_sweep();
    }
}

/// Whether an idle action would cancel work or be undone at once: a
/// snapshot is outstanding, or indexing, a usage collection or a build sync
/// runs, the first two of which take snapshots again and the last of which
/// indexes the workspace again when it ends.
pub(crate) fn busy(state: &ServerState) -> bool {
    state.workspace.db.outstanding_snapshots() > 0
        || state.workspace.indexing.is_some()
        || state.workspace.usages.is_running()
        || state.syncs.in_flight()
}

/// Run the idle action due at `now`, unless work would be cancelled by it,
/// and return the action it ran. Once the quiet period's last action ran,
/// the ticker parks until the client acts again.
pub(crate) fn tick(state: &mut ServerState, now: Instant) -> Option<Action> {
    if state.shutting_down {
        return None;
    }
    let action = state.workspace.idle.due(
        now,
        !state.workspace.overlays.is_empty() || !state.open.is_empty(),
    )?;
    if busy(state) {
        return None;
    }
    if let Some((scheduler, _)) = vlie_common::scheduler::Scheduler::current() {
        let (pool, _) = scheduler.background();
        let permit = pool.try_acquire_owned().ok()?;
        let flushed = scheduler.install(vlie_common::scheduler::Lane::Background, move || {
            let _permit = permit;
            run_action(state, action)
        });
        // The worker has dropped the memos; collect the main loop's heap
        // and ask the other workers to collect theirs when available.
        if flushed {
            vlie_common::memory::purge();
            scheduler.purge_workers();
        }
        return Some(action);
    }
    run_action(state, action);
    Some(action)
}

fn run_action(state: &mut ServerState, action: Action) -> bool {
    state.workspace.idle.done.insert(action);
    let oversized = match action {
        Action::Flush => {
            flush(state);
            false
        }
        Action::Sweep => {
            state.workspace.db.gc_sweep();
            false
        }
        Action::Measure => {
            let usage = vlie_salsa::memo_usage(&mut state.workspace.db);
            state.publish_memo_bytes(usage.bytes);
            if usage.structs > STRUCT_CEILING || usage.memos > MEMO_CEILING {
                tracing::info!(
                    structs = usage.structs,
                    memos = usage.memos,
                    "rebuilding the database from its inputs"
                );
                true
            } else {
                false
            }
        }
    };
    let pressure = state.workspace.overlays.is_empty()
        && state.open.is_empty()
        && state.workspace.idle.limit_bytes().is_some_and(|limit| {
            let Some(mut rss) = vlie_common::memory::current_rss() else {
                return false;
            };
            if rss > limit {
                state.workspace.usages.release_pages();
                rss = vlie_common::memory::current_rss().unwrap_or(rss);
            }
            state.workspace.idle.memory_pressure(rss)
        });
    if oversized || pressure {
        rebuild(state);
        flush(state);
        state
            .workspace
            .idle
            .rebuilt(vlie_common::memory::current_rss());
    }
    if action == Action::Flush {
        crate::window::trace(state, "idle memory flushed", String::new);
    }
    if state.workspace.idle.finished() {
        state.workspace.idle.parked.store(true, Ordering::Release);
    }
    action == Action::Flush || oversized || pressure
}

/// Replace the database with one built from its inputs, which drops the
/// intern tables and fixpoint memos Salsa never evicts. The file ids, the
/// VFS and the open documents stay, so a request answers as before.
///
/// Folder diagnostic configurations are copied with the other inputs;
/// the server keeps only owned configuration data and file IDs.
pub(crate) fn rebuild(state: &mut ServerState) {
    rebuild_into(state, VlieDatabase::new());
}

/// [`rebuild`] into `fresh`, an empty database.
fn rebuild_into(state: &mut ServerState, fresh: VlieDatabase) {
    state.workspace.diagnostics.lock().clear();
    state.workspace.db = state.workspace.db.rebuild_into(fresh);
    state.workspace.rebuilds.storage_rebuilt();
    set_capacities(
        &mut state.workspace.db,
        state.workspace.idle.budget,
        state.workspace.idle.diet_trees,
    );
}

/// The loopback event the ticker sends each second.
struct IdleTick;

/// Start the ticker that checks each second whether the client went quiet.
/// It parks while no idle action can come due, so an idle server doesn't
/// wake its main loop each second. Replacing the ticker stops the one
/// owned by the previous transport.
pub(crate) fn start(state: &mut ServerState) {
    state.workspace.idle.stop_ticker();
    let client = state.client.clone();
    let parked = state.workspace.idle.parked.clone();
    let wake = state.workspace.idle.wake.clone();
    let ticker = vlie_common::context::spawn(async move {
        let mut ticks = tokio::time::interval(TICK);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            if parked.load(Ordering::Acquire) {
                wake.notified().await;
                ticks.reset();
                continue;
            }
            if client.emit(IdleTick).is_err() {
                return;
            }
        }
    });
    state.workspace.idle.ticker = Some(Ticker(ticker));
}

/// Register the activity hook and the tick's handler.
pub fn register(router: &mut Router<ServerState>) {
    router.on_activity(activity);
    router.event::<IdleTick>(|state, IdleTick| {
        let now = Instant::now();
        release_open_store_pages(state, now);
        tick(state, now);
        ControlFlow::Continue(())
    });
    crate::host_link::register(router);
}

#[cfg(test)]
pub(crate) mod tests {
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
        state.syncs.start("/w".into());
        assert_eq!(tick(&mut state, later), None);
    }

    #[test]
    fn an_idle_tick_leaves_the_shutdown_flush_alone() {
        let mut state = ServerState::for_test();
        state.shutting_down = true;
        let later = state.workspace.idle.quiet_since + FLUSH_AFTER;
        assert_eq!(tick(&mut state, later), None);
        assert!(!state.workspace.idle.done.contains(&Action::Flush));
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
}
