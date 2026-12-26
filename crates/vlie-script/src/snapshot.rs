// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a run reads: one state of the workspace, and the analysis that
//! reports on it.

use std::sync::{Arc, LazyLock};

use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_salsa::VlieDatabase;
use vlie_starlark::args::ArgSchema;

/// Whether diagnostics come with the fixes they offer, which take longer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Fixes {
    /// The diagnostics alone.
    Omit,
    /// Each with its `fixes`.
    Include,
}

/// The diagnostics of the command line and the editor, which the embedding
/// application computes because they need its configuration and its worker
/// pool. A script reads the same objects those surfaces print (REQ-0782).
pub trait Analysis: Send + Sync {
    /// Formatting options of a file whose import block the script edits.
    fn format_options(
        &self,
        _: &VlieDatabase,
        _: FileId,
    ) -> vlie_service::formatting::FormatOptions {
        vlie_service::formatting::FormatOptions::default()
    }

    /// The files of `files` a check of the whole workspace reports on.
    fn checked(&self, _: &VlieDatabase, files: Vec<FileId>) -> Vec<FileId> {
        files
    }

    /// One JSON object per diagnostic of `files`, as `vlie check --format
    /// json` prints it, ordered by path and position. With [`Fixes::Omit`]
    /// the `fixes` are empty. Returns `None` when the analysis was cancelled.
    ///
    /// Cancelling the run cancels `db` and every handle cloned from it.
    /// Work that asks no query looks at `db`'s
    /// [`call_cancelled`](vlie_salsa::Db::call_cancelled).
    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: Fixes,
    ) -> Option<Vec<serde_json::Value>>;
}

/// The packaged scripts a run may list, found when `api` first asks, so a run
/// that never does reads no manifest.
pub type PackagedScripts =
    Arc<LazyLock<Vec<PackagedScriptInfo>, Box<dyn FnOnce() -> Vec<PackagedScriptInfo> + Send>>>;

/// The [`PackagedScripts`] `find` gives.
pub fn packaged_scripts(
    find: impl FnOnce() -> Vec<PackagedScriptInfo> + Send + 'static,
) -> PackagedScripts {
    Arc::new(LazyLock::new(Box::new(find)))
}

/// A packaged script as `api("scripts")` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagedScriptInfo {
    /// The name it is called by.
    pub name: SmolStr,
    /// What it answers, in one line.
    pub description: String,
    /// The arguments it declares.
    pub args: ArgSchema,
}

/// One state of a workspace, which the run owns until it ends.
pub struct Snapshot {
    /// The run's own handle to the database.
    pub db: VlieDatabase,
    /// The workspace root's logical path, without a trailing slash.
    pub root: SmolStr,
    /// Where diagnostics come from.
    pub analysis: Arc<dyn Analysis>,
    /// The packaged scripts the caller may run, in name order: the bundled
    /// ones and, once the user trusts it, the workspace's own (REQ-0792).
    pub scripts: PackagedScripts,
}
