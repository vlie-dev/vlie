// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state of a loaded workspace, kept current while a script runs.
//!
//! A run reads one snapshot. An edit of a source file waits for that
//! snapshot, which cancels the run, and the run starts again on the state
//! the edit leaves (REQ-0665).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use parking_lot::Mutex;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_script::StagedTurns;
use vlie_vfs::{
    ChangePipeline, FileDurability, NativeWatcher, SourceRootId, SourceRootRegistry, Vfs,
};

use crate::watch::start_watcher;

/// One state of the workspace: the database, file table, layout, and config.
#[derive(Clone)]
pub(crate) struct Revision {
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Arc<Vfs>,
    /// Source-root placement rules of `db`.
    pub(crate) layout: Arc<vlie_workspace::SourceLayout>,
    /// The diagnostics configuration of `db`.
    pub(crate) config: DiagnosticsConfig,
    pub(crate) editor_snapshot: Option<super::transaction::EditorSnapshot>,
    /// How the database that owns the workspace reads staged texts. `None`
    /// for a run that builds a private snapshot of them.
    pub(crate) turns: Option<Arc<dyn StagedTurns>>,
}

/// A workspace whose source files are followed until this is dropped.
pub(super) struct LiveWorkspace {
    current: Arc<Mutex<Revision>>,
    /// Ends with the workspace. `None` when nothing is followed.
    _follower: Option<Follower>,
}

/// The thread that applies edits, and what ends it.
struct Follower {
    ended: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Sends the edits the thread applies.
    _watcher: NativeWatcher,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the thread that follows a script's workspace panicked");
        }
    }
}

impl LiveWorkspace {
    /// Follows the files below `source_roots` from `loaded` on. When they
    /// can't be watched, each run answers from the state as loaded, and
    /// `on_warning` hears why.
    pub(super) fn new(
        loaded: Revision,
        project_root: &Path,
        source_roots: &[PathBuf],
        on_warning: &mut dyn FnMut(&str),
    ) -> LiveWorkspace {
        // The follower changes a file table of its own.
        let vfs = Vfs::clone(&loaded.vfs);
        let current = Arc::new(Mutex::new(loaded));
        // A workspace without a source file has nothing to follow.
        let follower = (!source_roots.is_empty())
            .then(|| follow(&current, vfs, project_root, source_roots))
            .and_then(|follower| {
                follower
                    .map_err(|e| {
                        on_warning(&format!(
                            "the workspace isn't watched, so edits during a run go unseen: {e}"
                        ));
                    })
                    .ok()
            });
        LiveWorkspace {
            current,
            _follower: follower,
        }
    }

    /// A static read-only view that starts no disk watcher (used for Git ref
    /// overlays).
    pub(super) fn read_only(
        db: VlieDatabase,
        vfs: Vfs,
        layout: vlie_workspace::SourceLayout,
        config: vlie_salsa::DiagnosticsConfig,
    ) -> LiveWorkspace {
        let current = Arc::new(Mutex::new(Revision {
            db,
            vfs: Arc::new(vfs),
            layout: Arc::new(layout),
            config,
            editor_snapshot: None,
            turns: None,
        }));
        LiveWorkspace {
            current,
            _follower: None,
        }
    }

    /// Runs a write turn on the revision the evaluator read, if it is still
    /// current. No other snapshot or disk update can start during the turn.
    pub(super) fn on_revision<R>(
        &self,
        expected: &Arc<Vfs>,
        work: impl FnOnce(&mut Revision) -> R,
    ) -> Option<R> {
        let mut current = self.current.lock();
        Arc::ptr_eq(expected, &current.vfs).then(|| work(&mut current))
    }

    /// The current state. Waits for an edit that is being applied, which in
    /// turn waits until every earlier snapshot is dropped.
    pub(super) fn revision(&self) -> Revision {
        self.current.lock().clone()
    }
}

fn follow(
    current: &Arc<Mutex<Revision>>,
    vfs: Vfs,
    project_root: &Path,
    source_roots: &[PathBuf],
) -> Result<Follower, String> {
    let mut registry = SourceRootRegistry::new();
    for (index, root) in source_roots.iter().enumerate() {
        let id = SourceRootId::new(u32::try_from(index).map_err(|e| e.to_string())?);
        registry.add(root.clone(), id, FileDurability::Medium);
    }
    let reader = vfs.disk_reader();
    let (mut pipeline, senders) = ChangePipeline::new(vfs, registry);
    let watcher = start_watcher(source_roots, senders.disk, reader)?;
    let ended = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("vlie-script-follow".to_owned())
        .stack_size(vlie_common::depth::stack_size())
        .spawn({
            let (current, ended) = (Arc::clone(current), Arc::clone(&ended));
            let root = project_root.to_path_buf();
            move || {
                while !ended.load(Ordering::Acquire) {
                    // Waits a moment at most while nothing changes.
                    let changes = pipeline.process();
                    if changes.is_empty() {
                        continue;
                    }
                    // A run asks for its next snapshot under this lock, so
                    // it sees the whole batch or none of it.
                    let mut current = current.lock();
                    vlie_workspace::apply_watch_changes(
                        &mut current.db,
                        pipeline.vfs_mut(),
                        std::slice::from_ref(&root),
                        changes,
                    );
                    current.vfs = Arc::new(pipeline.vfs().clone());
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Follower {
        ended,
        thread: Some(thread),
        _watcher: watcher,
    })
}
