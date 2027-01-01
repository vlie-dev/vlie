// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LSP disk event admission, membership discovery, and staged rescans.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A directory move applies its removal and discovery together. | incremental recomputation | REQ-8800 | `tests/crates/vlie-lsp-tests/tests/it/session_disk_rescans.rs::a_directory_file_operation_applies_both_halves_together` |

use std::path::Path;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_usage_collection::Collector;
use vlie_salsa::{FileId, VlieDatabase};
use vlie_vfs::{ChangeKind, DiskValidation, RawFileEvent, ValidatedChange, Vfs};
use vlie_workspace::{ChangeSummary, SourceLayout};

pub mod membership;
pub mod replay;
pub mod rescan;
pub use rescan::OperationWait;

/// Immediate source reports, or a staged batch that must remain together
/// until a directory walk returns.
pub enum EventPlan {
    Immediate {
        events: Vec<RawFileEvent>,
        rescans: Vec<RawFileEvent>,
    },
    Stage(Vec<RawFileEvent>),
}

/// What waits for work off the main loop: the files a discovery of the
/// folders places or rejects, and the directories a rescan reads.
#[derive(Default)]
pub struct Membership {
    /// The files that arrived on disk, or an editor closed, outside the
    /// workspace, and the members a discovery no longer selects that an
    /// editor holds.
    arrived: Vec<FileId>,
    /// Whether the latest membership discovery has yet to deliver.
    discovery_pending: bool,
    /// The directories a rescan reads off the main loop.
    rescans: rescan::Rescans,
}

impl Membership {
    /// A workspace discovery is now due, and these arrivals will wait for it.
    pub fn begin_discovery(&mut self, arrived: impl IntoIterator<Item = FileId>) {
        self.arrived.extend(arrived);
        self.discovery_pending = true;
    }

    /// The latest discovery did not deliver an outcome.
    pub fn cancel_discovery(&mut self) {
        self.discovery_pending = false;
    }

    /// Accumulate arrivals found by finite command discovery.
    pub fn add_arrivals(&mut self, arrived: impl IntoIterator<Item = FileId>) {
        self.arrived.extend(arrived);
    }

    /// Classify a report into events validated on the writer and a staged
    /// directory walk. File operations requiring a walk retain the entire batch.
    pub fn plan_events(&mut self, events: Vec<RawFileEvent>) -> EventPlan {
        let is_directory =
            |event: &RawFileEvent| event.kind == ChangeKind::Created && event.path.is_dir();
        if self.rescans.required() && (self.rescans.in_flight() || events.iter().any(is_directory))
        {
            return EventPlan::Stage(events);
        }
        let (rescans, immediate): (Vec<_>, Vec<_>) = events.into_iter().partition(is_directory);
        self.settle(immediate.iter().map(|event| event.path.as_path()));
        EventPlan::Immediate {
            events: immediate,
            rescans,
        }
    }

    /// Leave paths already settled by a newer writer-side report unchanged.
    pub fn settle<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) {
        self.rescans.settle(paths);
    }

    /// A file-operation transaction was resolved; return whether a waiter was released.
    pub fn finish_operations(&mut self, result: Result<(), String>) -> bool {
        self.rescans.finish_operations(result)
    }

    /// Whether a file operation waits for staged reads.
    pub fn operations_required(&self) -> bool {
        self.rescans.required()
    }

    /// Disk events still waiting for the latest rescan.
    pub fn pending_rescan_events(&self) -> &[RawFileEvent] {
        self.rescans.events()
    }

    /// Forget everything that waits, as a reload does with the database it
    /// was of.
    pub fn forget(&mut self) {
        self.arrived.clear();
        self.discovery_pending = false;
        self.rescans.forget();
    }

    /// Whether a discovery or file-operation stage must settle before a
    /// finite or shutdown turn takes its snapshot.
    pub fn discovery_pending(&self) -> bool {
        self.discovery_pending || self.rescans.required()
    }

    pub fn begin_file_operations(&mut self) {
        self.rescans.require_operations();
    }

    pub fn wait_for_file_operations(&self) -> Option<OperationWait> {
        self.rescans.wait_for_operations()
    }

    /// Whether `file` waits for a discovery to place or reject it.
    pub fn waits_for(&self, file: FileId) -> bool {
        self.arrived.contains(&file)
    }
}

/// A failed source read cannot establish a complete result for a request
/// waiting on the file operation.
pub fn operation_result(validated: &DiskValidation) -> Result<(), String> {
    if let Some(path) = validated.unread.first() {
        Err(format!(
            "could not read {}; retry after workspace discovery",
            path.display()
        ))
    } else {
        Ok(())
    }
}

/// Record paths to retry when a disk validation could not read them.
pub fn record_unread(client: &Client, layout: &mut SourceLayout, validated: &mut DiskValidation) {
    if let Some(first) = validated.unread.first() {
        vlie_lsp_protocol::window_log::log_error(
            client,
            format!(
                "could not read {} changed paths (first: {}); \
                 workspace discovery will retry unread paths",
                validated.unread.len(),
                first.display()
            ),
        );
        layout.record_unread(std::mem::take(&mut validated.unread));
    }
}

/// Whether `path` names a Gradle, Maven, or Bazel build input file.
pub fn is_build_file(path: &Path) -> bool {
    vlie_sync_dispatch::is_build_input(path)
}

/// Apply validated source changes, place arrivals provisionally and update
/// the retained usage indexes, within an admitted writer batch.
pub fn apply_validated(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    usages: &mut Collector,
    changes: Vec<ValidatedChange>,
) -> ChangeSummary {
    let summary = vlie_workspace::apply_disk_changes(db, vfs, changes);
    if summary.needs_reconcile() {
        for file in vlie_workspace::place_arrivals(db, vfs, &summary.arrived) {
            usages.track(vfs, file);
        }
    }
    usages.retire(db, vfs, &summary);
    summary
}
