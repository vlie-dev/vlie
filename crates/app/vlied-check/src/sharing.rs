// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Content interner and sibling-worktree snapshot hooks used during workspace loading.

use std::path::Path;
use std::sync::Arc;

/// Lookup callback finding a warm sibling base snapshot in `partition` whose
/// root differs from `root`.
pub type SiblingLookup = dyn Fn(vlie_workspace::InternerPartition, &Path) -> Option<Arc<vlie_workspace_git::SiblingBase>>
    + Send
    + Sync;

/// Publication callback recording (or clearing on `None`) a session's disk-only
/// sibling base snapshot.
pub type SiblingPublisher = dyn Fn(Option<Arc<vlie_workspace_git::SiblingBase>>) + Send + Sync;

/// Daemon-provided content interner and sibling coordination hooks for one
/// workspace session.
#[derive(Clone)]
pub struct SharingContext {
    /// Daemon-wide content-addressed interner.
    pub interner: Arc<vlie_workspace::ContentInterner>,
    /// Tenant partition key for this session.
    pub tenant: vlie_workspace::TenantId,
    /// Find a warm sibling worktree in the same `(TenantId, RepoGroupId)`.
    pub find_sibling: Arc<SiblingLookup>,
    /// Publish or clear this session's disk-only base snapshot.
    pub publish_sibling: Arc<SiblingPublisher>,
}
