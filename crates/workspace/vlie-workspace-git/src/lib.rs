// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Git worktree delta (`gix-index`), Git change scopes, read-only Git ref
//! overlays, and sibling worktree delta attach for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;

mod attach;
mod delta;
mod git_scope;
mod ref_overlay;

pub use attach::{
    AttachReport, PreparedAttach, RefreshSiblingBaseArgs, SiblingBase, apply_prepared_attach,
    attach_sibling_workspace, bootstrap_workspace_interned, prepare_sibling_attach,
    prepare_sibling_attach_with_progress, refresh_sibling_base,
};
pub use delta::{
    DeltaMethod, DetailedWorktreeDelta, UnchangedFileStats, WorktreeDelta, worktree_delta,
    worktree_delta_detailed,
};
pub use git_scope::{GitChange, GitChangeKind, GitChangeScope, GitFallback, GitRefDelta, GitScope};
pub use ref_overlay::{
    RefOverlayReport, bootstrap_ref_overlay, bootstrap_ref_overlay_from_delta,
};
pub use vlie_workspace::WorkingTreeSnapshot;
