// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construct a server state for tests that drive it without a wire.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use vlie_core::{FileId, Language};
use vlie_lsp_memory::IdleTick;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_session::server::ServerState;
use vlie_salsa::{
    AvailabilityLevel, Durability, VfsChange, VlieDatabase, Workspace as WorkspaceInput,
    apply_vfs_changes,
};
use vlie_test_mocks::lsp::Events;
use vlie_vfs::{FileLanguage, Vfs};

/// Recorded Salsa query events from an instrumented database.
pub type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// Replace `state`'s database with a logged copy of its current inputs.
pub fn log_queries(state: &mut ServerState) -> Logs {
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    vlie_lsp_session::idle::rebuild_into(state, VlieDatabase::with_logs(logs.clone()));
    logs
}

/// A client whose transport has ended.
pub fn closed_client() -> Client {
    Client::closed(Arc::new(CapabilityFilter::new()))
}

/// A server whose client is gone, for tests that drive the state alone.
pub fn closed_state() -> ServerState {
    ServerState::new(closed_client())
}

/// Seed `state` directly in memory for `root` and `files` without walking the
/// filesystem via `vlie_workspace::bootstrap_workspace`.
///
/// Each `(relative_path, text)` entry is interned into `state.workspace.vfs`
/// and `state.workspace.db` without disk I/O, `state.roots`,
/// `state.connection_roots`, and `state.workspace.source_roots` are set to the
/// canonicalized `root`, and `state.workspace.db` availability is raised to
/// `level`. Returns the canonicalized `root` and the interned [`FileId`]s in
/// input order.
pub fn seed_in_memory_workspace(
    state: &mut ServerState,
    root: &Path,
    files: &[(&str, &str)],
    level: AvailabilityLevel,
) -> (PathBuf, Vec<FileId>) {
    let canonical = Vfs::canonical_path(root);
    let mut indexed = Vec::with_capacity(files.len());
    let mut changes = Vec::with_capacity(files.len());
    for &(relative, text) in files {
        let path = canonical.join(relative);
        let file_lang = FileLanguage::from_path(&path);
        let file = state.workspace.vfs.intern_file(&path, file_lang);
        let language = match file_lang {
            FileLanguage::Java => Language::Java,
            FileLanguage::Kotlin => Language::Kotlin,
            FileLanguage::KotlinScript => Language::KotlinScript,
            FileLanguage::Groovy => Language::Groovy,
            FileLanguage::Unknown => Language::Unknown,
        };
        changes.push(VfsChange::create(
            file,
            text.into(),
            language,
            vlie_core::logical_path(&path),
            Durability::MEDIUM,
        ));
        indexed.push(file);
    }
    if !changes.is_empty() {
        apply_vfs_changes(&mut state.workspace.db, &changes);
    }
    let ws = WorkspaceInput::new(&state.workspace.db, Arc::from(indexed.as_slice()));
    state.workspace.db.set_workspace_handle(ws);
    state.roots = vec![canonical.clone()];
    state.connection_roots = Some(vec![canonical.clone()]);
    state.workspace.source_roots = vec![canonical.clone()];
    state.workspace.layout = Default::default();
    state.workspace.db.set_availability(level);
    (canonical, indexed)
}

/// Register a single in-memory source file into `state.workspace.vfs`,
/// `state.workspace.db`, and `Workspace::files` without touching disk or
/// `SourceLayout`.
pub fn register_in_memory_file(state: &mut ServerState, path: &Path, text: &str) -> FileId {
    use salsa::Setter as _;
    use vlie_salsa::Db as _;

    let file_lang = FileLanguage::from_path(path);
    let file = state.workspace.vfs.intern_file(path, file_lang);
    let language = match file_lang {
        FileLanguage::Java => Language::Java,
        FileLanguage::Kotlin => Language::Kotlin,
        FileLanguage::KotlinScript => Language::KotlinScript,
        FileLanguage::Groovy => Language::Groovy,
        FileLanguage::Unknown => Language::Unknown,
    };
    let canonical = state.workspace.vfs.file_path(file).to_path_buf();
    apply_vfs_changes(
        &mut state.workspace.db,
        &[VfsChange::create(
            file,
            text.into(),
            language,
            vlie_core::logical_path(&canonical),
            Durability::LOW,
        )],
    );
    if let Some(ws) = state.workspace.db.workspace() {
        let mut files = ws.files(&state.workspace.db).to_vec();
        if !files.contains(&file) {
            files.push(file);
            ws.set_files(&mut state.workspace.db)
                .to(Arc::from(files.as_slice()));
        }
    } else {
        let ws = WorkspaceInput::new(&state.workspace.db, Arc::from([file]));
        state.workspace.db.set_workspace_handle(ws);
    }
    file
}

/// How many full parses `logs` recorded since the last call. Salsa's
/// memory report counts an evicted memo as a memo, because eviction
/// drops the value and keeps the dependencies, so a recomputed parse is
/// what shows the value went. The log is the test's own database's,
/// so a test running beside it parses nothing into it.
pub fn full_parses(logs: &Logs) -> usize {
    let mut guard = logs.lock();
    let ran = guard.replace(Vec::new()).unwrap();
    ran.iter()
        .filter(|event| event.contains("full_cst("))
        .count()
}

/// Whether the idle ticker behind `ticks` still runs, on a paused clock.
pub async fn tick_again(ticks: &mut Events<IdleTick>) -> bool {
    // A tick sent before the last change may still be on its way.
    ticks.within(Duration::from_millis(1)).await;
    !ticks.within(Duration::from_secs(3)).await.is_empty()
}

/// How many jobs of `kind` the workspace of `state` has started. Their
/// generations count from one, so the latest one is their number.
pub fn jobs_started(state: &ServerState, kind: &'static str) -> u64 {
    const MORE_THAN_A_TEST_STARTS: u64 = 1000;
    (1..MORE_THAN_A_TEST_STARTS)
        .find(|&generation| state.workspace.jobs.is_latest(kind, generation))
        .unwrap_or(0)
}
