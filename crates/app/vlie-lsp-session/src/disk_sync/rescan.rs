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
pub struct OperationWait(watch::Receiver<OperationOutcome>);

impl OperationWait {
    pub async fn ready(mut self) -> Result<(), ResponseError> {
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
    pub(super) fn events(&self) -> &[RawFileEvent] {
        self.events.events()
    }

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
pub struct Rescanned {
    pub generation: u64,
    pub stage: Result<DiskStage, String>,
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
pub fn rescanned(state: &mut ServerState, Rescanned { generation, stage }: Rescanned) {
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
    let applied = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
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
