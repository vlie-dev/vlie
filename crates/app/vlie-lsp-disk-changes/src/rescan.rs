// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Staged directory reports and waits for file-operation completion.

use super::Membership;
use async_lsp::{ErrorCode, ResponseError};
use rustc_hash::FxHashSet;
use std::path::{Path, PathBuf};
use tokio::sync::watch;
use vlie_vfs::{CoalescedEvents, DiskStage, DiskStagePlan, RawFileEvent, Vfs};

type OperationOutcome = Option<Result<(), String>>;

/// A request's wait for the pending file-operation batch, with no snapshot
/// or analysis permit held.
pub struct OperationWait(watch::Receiver<OperationOutcome>);

impl OperationWait {
    /// Wait until the batch is applied.
    ///
    /// # Errors
    ///
    /// Fails the request when the batch could not be read or applied, or the
    /// workspace closed before it was.
    pub async fn ready(mut self) -> Result<(), ResponseError> {
        let settled = self.0.wait_for(Option::is_some).await.ok();
        settled
            .and_then(|outcome| outcome.clone())
            .unwrap_or_else(|| Err("workspace closed during file operations".to_owned()))
            .map_err(|message| ResponseError::new(ErrorCode::REQUEST_FAILED, message))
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
pub struct Rescanned {
    /// The watch generation the read began in.
    pub generation: u64,
    /// What the disk held, or why it could not be read.
    pub stage: Result<DiskStage, String>,
}

impl Membership {
    /// Extend the pending directory report and capture the off-writer reads.
    pub fn prepare_rescan(
        &mut self,
        vfs: &Vfs,
        reports: impl IntoIterator<Item = RawFileEvent>,
    ) -> DiskStagePlan {
        for report in reports {
            self.rescans.events.push(report);
        }
        self.rescans.settled.clear();
        vfs.prepare_disk_stage(self.rescans.events.events())
    }

    /// Accept the latest stage, preserving paths settled by newer reports.
    pub fn accept_rescan(
        &mut self,
        current: u64,
        rescan: Rescanned,
    ) -> Option<Result<DiskStage, String>> {
        if rescan.generation != current || !self.rescans.in_flight() {
            return None;
        }
        self.rescans.events.clear();
        let settled = std::mem::take(&mut self.rescans.settled);
        Some(rescan.stage.map(|mut stage| {
            for path in settled {
                stage.leave(&path);
            }
            stage
        }))
    }
}
