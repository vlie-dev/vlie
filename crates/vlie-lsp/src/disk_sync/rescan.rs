// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rescans of whole directories, such as each root the server's watcher
//! reports after an error, walked and read off the main loop (REQ-6049).
//!
//! The main loop only records what to rescan and starts a disk job, which
//! reads the VFS's captured disk stage plan without holding the VFS. The latest job of the
//! current watch generation is applied without a read, leaving a file an
//! editor opened since with its editor text and a path a later report
//! settled as that report read it.

use std::path::{Path, PathBuf};

use async_lsp::{ErrorCode, ResponseError};
use rustc_hash::FxHashSet;
use tokio::sync::watch;
use vlie_vfs::{CoalescedEvents, DiskStage, FileDurability, RawFileEvent};

use crate::router::Router;
use crate::server::ServerState;

type OperationOutcome = Option<Result<(), String>>;

/// A request's wait for the pending file-operation batch, with no snapshot
/// or analysis permit held.
pub(crate) struct OperationWait(watch::Receiver<OperationOutcome>);

impl OperationWait {
    pub(crate) async fn ready(mut self) -> Result<(), ResponseError> {
        let result = self.0.wait_for(Option::is_some).await.map_err(|_| {
            ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                "workspace closed during file operations",
            )
        })?;
        match result.as_ref() {
            Some(Ok(())) => Ok(()),
            Some(Err(message)) => Err(ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                message.clone(),
            )),
            None => Err(ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                "file operations did not settle",
            )),
        }
    }
}

/// The reports a rescan reads off the main loop, and the paths the main
/// loop settled while it reads them. A file operation that needs a walk
/// keeps its entire notification together and holds subsequent requests
/// until the stage lands.
#[derive(Default)]
pub(super) struct Rescans {
    events: CoalescedEvents,
    settled: FxHashSet<PathBuf>,
    operations: Option<watch::Sender<OperationOutcome>>,
}

impl Rescans {
    pub(super) fn forget(&mut self) {
        self.events.clear();
        self.settled.clear();
        self.finish_operations(Err(
            "workspace reloaded during file operations; retry after indexing".into(),
        ));
    }

    pub(super) fn require_operations(&mut self) {
        self.operations
            .get_or_insert_with(|| watch::channel(None).0);
    }

    pub(super) fn required(&self) -> bool {
        self.operations.is_some()
    }

    pub(super) fn in_flight(&self) -> bool {
        !self.events.is_empty()
    }

    pub(super) fn wait_for_operations(&self) -> Option<OperationWait> {
        self.operations
            .as_ref()
            .map(|pending| OperationWait(pending.subscribe()))
    }

    pub(super) fn finish_operations(&mut self, result: Result<(), String>) -> bool {
        if let Some(pending) = self.operations.take() {
            pending.send_replace(Some(result));
            true
        } else {
            false
        }
    }

    /// The main loop validated these paths, so the ordinary watcher rescan
    /// leaves them as they are.
    pub(super) fn settle<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        if self.events.is_empty() {
            return;
        }
        self.settled
            .extend(paths.into_iter().map(Path::to_path_buf));
    }
}

/// What a rescan read from disk, off the main loop under watch generation
/// `generation`.
struct Rescanned {
    generation: u64,
    stage: Result<DiskStage, String>,
}

/// Walk and read every report that still waits. A new stage supersedes
/// the previous one and rereads the disk after the intervening reports.
pub(super) fn later(state: &mut ServerState, reports: impl IntoIterator<Item = RawFileEvent>) {
    let rescans = &mut state.workspace.membership.rescans;
    for report in reports {
        rescans.events.push(report);
    }
    rescans.settled.clear();
    let plan = state
        .workspace
        .vfs
        .prepare_disk_stage(rescans.events.events());
    let generation = state.workspace.watch.generation();
    crate::executor::spawn_disk_job(
        state,
        "rescan",
        move || Rescanned {
            generation,
            stage: Ok(plan.read()),
        },
        move |message| Rescanned {
            generation,
            stage: Err(message),
        },
    );
}

/// Apply the latest rescan, unless a reload replaced the database since it
/// began. The main loop reads nothing here: the stage holds what the disk
/// held, a file an editor opened since keeps its editor text (REQ-1085),
/// and a path a later report settled keeps what that report read.
fn rescanned(state: &mut ServerState, Rescanned { generation, stage }: Rescanned) {
    if generation != state.workspace.watch.generation()
        || !state.workspace.membership.rescans.in_flight()
    {
        return;
    }
    let rescans = &mut state.workspace.membership.rescans;
    rescans.events.clear();
    let settled = std::mem::take(&mut rescans.settled);
    let mut stage = match stage {
        Ok(stage) => stage,
        Err(message) => {
            super::finish_operations(
                state,
                Err(format!(
                    "could not finish the file-operation rescan: {message}; restart the workspace \
                     and retry"
                )),
            );
            return;
        }
    };
    for path in settled {
        stage.leave(&path);
    }
    // An unexpected unwind during validation or application must release
    // requests waiting for this batch before it reaches event isolation.
    let applied = vlie_common::isolation::catch(std::panic::AssertUnwindSafe(|| {
        let validated = state
            .workspace
            .vfs
            .apply_disk_stage(stage, |_| FileDurability::Medium);
        let result = super::operation_result(&validated);
        super::apply(state, validated);
        result
    }));
    match applied {
        Ok(result) => super::finish_operations(state, result),
        Err(payload) => {
            if state.workspace.membership.rescans.required() {
                state.reload();
            }
            std::panic::resume_unwind(payload);
        }
    }
}

/// Register the handler of the rescans' results.
pub(super) fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Rescanned>(router, rescanned);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_sync::tests::{open, state_over, sync};
    use vlie_vfs::ChangeKind;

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
        assert_eq!(state.workspace.membership.rescans.events.len(), 1);
        assert_eq!(
            state.workspace.membership.rescans.events.events()[0].path,
            root
        );

        // The job has read the disk, and its result is still on its way.
        let events = [RawFileEvent {
            path: root.clone(),
            kind: ChangeKind::Created,
        }];
        let stale = state.workspace.vfs.prepare_disk_stage(&events).read();
        let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
        let params = serde_json::from_value(serde_json::json!({
            "textDocument": { "uri": crate::uri::from_path(&a), "version": 2 },
            "contentChanges": [{ "text": "class A { int editor; }" }],
        }))
        .unwrap();
        state.did_change(params);
        assert_eq!(text_of(&state, &a), "class A { int editor; }");

        let generation = state.workspace.watch.generation();
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: Ok(stage),
            },
        );
        assert_eq!(text_of(&state, &b), "class B { int disk; }");
        assert_eq!(text_of(&state, &a), "class A { int editor; }");
        assert!(state.workspace.membership.rescans.events.is_empty());

        std::fs::write(&b, "class B { int later; }").unwrap();
        state.workspace.watch.invalidate();
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: Ok(stale),
            },
        );
        assert_eq!(text_of(&state, &b), "class B { int disk; }");
    }

    /// The deletion half of a directory move cannot reach the database
    /// until the new directory's source reads are ready too.
    #[tokio::test]
    async fn a_directory_file_operation_applies_both_halves_together() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let old = root.join("old");
        let new = root.join("new");
        std::fs::create_dir(&old).unwrap();
        let files = [("A.java", "class A {}"), ("B.kt", "class B")];
        for (name, text) in files {
            std::fs::write(old.join(name), text).unwrap();
        }
        let mut state = state_over(&root);
        std::fs::rename(&old, &new).unwrap();
        state.workspace.membership.begin_file_operations();
        super::super::sync_paths(
            &mut state,
            [
                (old.clone(), ChangeKind::Deleted),
                (new.clone(), ChangeKind::Created),
            ],
        );
        let wait = state
            .workspace
            .membership
            .wait_for_file_operations()
            .unwrap();
        for (name, text) in files {
            assert_eq!(text_of(&state, &old.join(name)), text);
            assert!(state.workspace.vfs.lookup(&new.join(name)).is_none());
        }

        // A later report of the source deletion cannot split the batch.
        sync(&mut state, &old, ChangeKind::Deleted);
        assert!(
            state
                .workspace
                .membership
                .wait_for_file_operations()
                .is_some()
        );
        let rescan = &state.workspace.membership.rescans;
        let stage = state
            .workspace
            .vfs
            .prepare_disk_stage(rescan.events.events())
            .read();
        let generation = state.workspace.watch.generation();
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: Ok(stage),
            },
        );
        wait.ready().await.unwrap();
        assert!(
            state
                .workspace
                .membership
                .wait_for_file_operations()
                .is_none()
        );
        for (name, text) in files {
            let removed = state.workspace.vfs.lookup(&old.join(name)).unwrap();
            assert!(state.workspace.db.lookup_file(removed).is_none());
            assert_eq!(text_of(&state, &new.join(name)), text);
        }
    }

    #[tokio::test]
    async fn a_failed_rescan_releases_only_requests_of_its_generation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let mut state = state_over(&root);
        state.workspace.watch.invalidate();
        state.workspace.membership.begin_file_operations();
        sync(&mut state, &root, ChangeKind::Created);
        let wait = state
            .workspace
            .membership
            .wait_for_file_operations()
            .unwrap();
        let generation = state.workspace.watch.generation();
        rescanned(
            &mut state,
            Rescanned {
                generation: generation - 1,
                stage: Err("obsolete read".into()),
            },
        );
        assert!(
            state
                .workspace
                .membership
                .wait_for_file_operations()
                .is_some()
        );
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: Err("failed read".into()),
            },
        );
        assert!(wait.ready().await.is_err());
        assert!(
            state
                .workspace
                .membership
                .wait_for_file_operations()
                .is_none()
        );
        assert!(!state.workspace.membership.rescans.in_flight());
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
        let stage = state.workspace.vfs.prepare_disk_stage(&events).read();
        std::fs::write(&a, "class A { int later; }").unwrap();
        sync(&mut state, &a, ChangeKind::Modified);
        assert_eq!(text_of(&state, &a), "class A { int later; }");

        let generation = state.workspace.watch.generation();
        rescanned(
            &mut state,
            Rescanned {
                generation,
                stage: Ok(stage),
            },
        );
        assert_eq!(text_of(&state, &a), "class A { int later; }");
    }
}
