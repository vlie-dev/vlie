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

use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_disk_changes::rescan::Rescanned;
use vlie_vfs::{FileDurability, RawFileEvent};

/// Walk and read every report that still waits. A new stage supersedes
/// the previous one and rereads the disk after the intervening reports.
pub(super) fn later(state: &mut ServerState, reports: impl IntoIterator<Item = RawFileEvent>) {
    let plan = state
        .workspace
        .membership
        .prepare_rescan(&state.workspace.vfs, reports);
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
pub fn rescanned(state: &mut ServerState, rescan: Rescanned) {
    let generation = state.workspace.watch.generation();
    let Some(stage) = state.workspace.membership.accept_rescan(generation, rescan) else {
        return;
    };
    let stage = match stage {
        Ok(stage) => stage,
        Err(message) => {
            super::finish_operations(
                state,
                Err(format!(
                    "could not finish the file-operation rescan: {message}; restart the workspace and retry"
                )),
            );
            return;
        }
    };
    // An unexpected unwind during validation or application must release
    // requests waiting for this batch before it reaches event isolation.
    let applied = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
        let validated = state
            .workspace
            .vfs
            .apply_disk_stage(stage, |_| FileDurability::Medium);
        let result = vlie_lsp_disk_changes::operation_result(&validated);
        super::apply(state, validated);
        result
    }));
    match applied {
        Ok(result) => super::finish_operations(state, result),
        Err(payload) => {
            if state.workspace.membership.operations_required() {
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
