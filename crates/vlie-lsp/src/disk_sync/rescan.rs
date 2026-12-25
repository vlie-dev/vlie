// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rescans of whole directories, such as each root the server's watcher
//! reports after an error, walked and read off the main loop (REQ-6049).
//!
//! The main loop only records what to rescan and starts a disk job, which
//! reads with the VFS's `DiskReader` and no VFS. The latest job of the
//! current watch generation is applied without a read, leaving a file an
//! editor opened since with its editor text and a path a later report
//! settled as that report read it.

use std::path::{Path, PathBuf};

use vlie_vfs::{ChangeKind, DiskStage, FileDurability, RawFileEvent};

use crate::router::Router;
use crate::server::ServerState;

/// The directories a rescan reads off the main loop, and the paths the main
/// loop settled while it reads them.
#[derive(Default)]
pub(super) struct Rescans {
    /// The directories the rescan job in flight reads.
    dirs: Vec<PathBuf>,
    /// The paths a report settled on the main loop since that job began,
    /// which its older reads leave as they are.
    settled: Vec<PathBuf>,
}

impl Rescans {
    /// Forget every directory and path, as a reload does with the database
    /// they were of.
    pub(super) fn forget(&mut self) {
        self.dirs.clear();
        self.settled.clear();
    }

    /// Record that the main loop validated `paths` itself, so the rescan in
    /// flight, which may have read them before, leaves them as they are.
    /// With no rescan in flight there is nothing to record.
    pub(super) fn settle<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        if self.dirs.is_empty() {
            return;
        }
        for path in paths {
            if !self.settled.iter().any(|settled| settled == path) {
                self.settled.push(path.to_path_buf());
            }
        }
    }
}

/// What a rescan read from disk, off the main loop under watch generation
/// `generation`.
struct Rescanned {
    generation: u64,
    stage: DiskStage,
}

/// Walk and read `dirs`, with every directory a rescan still waits for,
/// off the main loop, as [`DiskStage::read`] does with the VFS's reader and
/// no VFS. Each call starts a job that supersedes the one in flight and
/// reads after every report the main loop has settled, so its result is
/// newer than they are; [`rescanned`] applies it.
pub(super) fn later(state: &mut ServerState, dirs: impl IntoIterator<Item = PathBuf>) {
    let rescans = &mut state.workspace.membership.rescans;
    for dir in dirs {
        if !rescans.dirs.contains(&dir) {
            rescans.dirs.push(dir);
        }
    }
    rescans.settled.clear();
    let events: Vec<RawFileEvent> = rescans
        .dirs
        .iter()
        .map(|path| RawFileEvent {
            path: path.clone(),
            kind: ChangeKind::Created,
        })
        .collect();
    let reader = state.workspace.vfs.disk_reader();
    let generation = state.workspace.watch.generation();
    crate::executor::spawn_disk_job(
        state,
        "rescan",
        move || {
            Some(Rescanned {
                generation,
                stage: DiskStage::read(&reader, &events),
            })
        },
        |_| None,
    );
}

/// Apply the latest rescan, unless a reload replaced the database since it
/// began. The main loop reads nothing here: the stage holds what the disk
/// held, a file an editor opened since keeps its editor text (REQ-1085),
/// and a path a later report settled keeps what that report read.
fn rescanned(
    state: &mut ServerState,
    Rescanned {
        generation,
        mut stage,
    }: Rescanned,
) {
    if generation != state.workspace.watch.generation() {
        return;
    }
    let rescans = &mut state.workspace.membership.rescans;
    rescans.dirs.clear();
    for path in std::mem::take(&mut rescans.settled) {
        stage.leave(&path);
    }
    let validated = state
        .workspace
        .vfs
        .apply_disk_stage(stage, |_| FileDurability::Medium);
    super::apply(state, validated);
}

/// Register the handler of the rescans' results.
pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<Rescanned>>(router, |state, result| {
        if let Some(result) = result {
            rescanned(state, result);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_sync::tests::{open, state_over, sync};

    fn text_of(state: &ServerState, path: &Path) -> String {
        let file = state.workspace.vfs.lookup(path).unwrap();
        let sf = state.workspace.db.lookup_file(file).unwrap();
        sf.content(&state.workspace.db).to_string()
    }

    /// REQ-6049, REQ-8255, REQ-1085: a root the watcher reports for a
    /// rescan is read off the main loop, which takes nothing in when the
    /// report arrives; an edit the editor sends while the rescan is stalled
    /// goes through, and the rescan's result then updates the other files
    /// and leaves the edited one with its editor text. A rescan of an
    /// earlier watch generation is dropped.
    #[tokio::test]
    async fn an_edit_proceeds_while_a_rescan_is_read_off_the_main_loop() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (a, b) = (root.join("A.java"), root.join("B.java"));
        std::fs::write(&a, "class A {}").unwrap();
        std::fs::write(&b, "class B {}").unwrap();
        let mut state = state_over(&root);
        open(&mut state, &a, "class A {}");
        std::fs::write(&a, "class A { int disk; }").unwrap();
        std::fs::write(&b, "class B { int disk; }").unwrap();

        let before = state.workspace.internal_changes;
        sync(&mut state, &root, ChangeKind::Created);
        assert_eq!(
            state.workspace.internal_changes, before,
            "the loop read the tree"
        );
        assert_eq!(text_of(&state, &b), "class B {}");
        assert_eq!(
            state.workspace.membership.rescans.dirs,
            std::slice::from_ref(&root)
        );

        // The job has read the disk, and its result is still on its way.
        let events = [RawFileEvent {
            path: root.clone(),
            kind: ChangeKind::Created,
        }];
        let stale = DiskStage::read(&state.workspace.vfs.disk_reader(), &events);
        let stage = DiskStage::read(&state.workspace.vfs.disk_reader(), &events);
        let params = serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": crate::uri::from_path(&a), "version": 2 },
            "contentChanges": [{ "text": "class A { int editor; }" }],
        }))
        .unwrap();
        state.did_change(params);
        assert_eq!(text_of(&state, &a), "class A { int editor; }");

        let generation = state.workspace.watch.generation();
        rescanned(&mut state, Rescanned { generation, stage });
        assert_eq!(text_of(&state, &b), "class B { int disk; }");
        assert_eq!(text_of(&state, &a), "class A { int editor; }");
        assert!(state.workspace.membership.rescans.dirs.is_empty());

        std::fs::write(&b, "class B { int later; }").unwrap();
        state.workspace.watch.invalidate();
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: stale,
            },
        );
        assert_eq!(text_of(&state, &b), "class B { int disk; }");
    }

    /// A file a report settles on the main loop while a rescan is in flight
    /// keeps what that report read, whatever the rescan read before it.
    #[tokio::test]
    async fn a_rescan_leaves_what_a_later_report_settled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let a = root.join("A.java");
        std::fs::write(&a, "class A {}").unwrap();
        let mut state = state_over(&root);

        std::fs::write(&a, "class A { int staged; }").unwrap();
        sync(&mut state, &root, ChangeKind::Created);
        let events = [RawFileEvent {
            path: root.clone(),
            kind: ChangeKind::Created,
        }];
        let stage = DiskStage::read(&state.workspace.vfs.disk_reader(), &events);
        std::fs::write(&a, "class A { int later; }").unwrap();
        sync(&mut state, &a, ChangeKind::Modified);
        assert_eq!(text_of(&state, &a), "class A { int later; }");

        let generation = state.workspace.watch.generation();
        rescanned(&mut state, Rescanned { generation, stage });
        assert_eq!(text_of(&state, &a), "class A { int later; }");
    }
}
