// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only Git ref overlays over a workspace without a physical worktree.
//!
//! Resolves a Git ref via [`GitScope`](crate::GitScope), refuses refs whose build or
//! configuration files differ from the working tree, and populates a separate
//! read-only [`Vfs`](vlie_vfs::Vfs) and Salsa [`Db`](vlie_salsa::Db) view:
//! - Unchanged files share their decoded `Arc<str>` (and any `SharedContent`
//!   handle) with the working tree when a [`WorkingTreeSnapshot`](vlie_workspace::WorkingTreeSnapshot) is provided.
//! - Files modified at the ref or deleted in the working tree take the ref's
//!   raw Git blob bytes, decoded with their source root's encoding.
//! - Files absent at the ref (added or untracked in the working tree) are
//!   omitted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{DiskRead, Vfs};
pub use vlie_workspace::WorkingTreeSnapshot;
use vlie_workspace::bootstrap::{
    BootstrapReport, VirtualRefOverlay, apply_workspace_scan, discover_workspace_with_ref_overlay,
};

use crate::git_scope::{GitFallback, GitRefDelta, GitScope};

/// Outcome of loading a read-only Git ref overlay into a fresh `Vfs` and `Db`.
#[derive(Debug, Clone)]
pub struct RefOverlayReport {
    /// Standard bootstrap report for the ref overlay view.
    pub bootstrap: BootstrapReport,
    /// Unchanged files whose text was shared directly from the working tree
    /// snapshot without reading from disk.
    pub shared_files: usize,
    /// Files populated from the ref's Git blobs.
    pub blob_files: usize,
    /// Working-tree source paths omitted because they are absent at the ref.
    pub removed_files: usize,
}

/// Resolve `reference` against `workspace_root` using [`GitScope`] and load a
/// second, read-only `Vfs` and Salsa `Db` view representing the workspace at
/// `reference`.
///
/// Unchanged files share their `Arc<str>` text (and any `SharedContent`) with
/// `working_tree` when provided; changed or working-tree-deleted files take
/// the ref's raw Git blob text; files absent at the ref are omitted.
///
/// # Errors
/// Returns [`GitFallback::BuildFilesChanged`] naming all differing build files
/// when build or configuration inputs differ between `reference` and the
/// working tree, or another [`GitFallback`] when Git cannot resolve or read
/// `reference`.
pub fn bootstrap_ref_overlay(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    workspace_root: &Path,
    reference: &str,
    working_tree: Option<&WorkingTreeSnapshot>,
) -> Result<RefOverlayReport, GitFallback> {
    let scope = GitScope::new(workspace_root)?;
    let delta = scope.ref_delta(reference)?;
    Ok(bootstrap_ref_overlay_from_delta(
        db,
        vfs,
        scope.root(),
        delta,
        working_tree,
    ))
}

/// Populate `db` and `vfs` from a pre-computed [`GitRefDelta`].
pub fn bootstrap_ref_overlay_from_delta(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    workspace_root: &Path,
    delta: GitRefDelta,
    working_tree: Option<&WorkingTreeSnapshot>,
) -> RefOverlayReport {
    let canonical_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let removed_files = delta.removed.len();
    let files: FxHashMap<PathBuf, Vec<u8>> = delta
        .files
        .into_iter()
        .map(|(rel, bytes)| (canonical_root.join(rel), bytes))
        .collect();
    let removed: FxHashSet<PathBuf> = delta
        .removed
        .into_iter()
        .map(|rel| canonical_root.join(rel))
        .collect();

    let reader = vfs.disk_reader();
    let virtual_overlay = VirtualRefOverlay {
        files: &files,
        removed: &removed,
        working_tree,
    };
    let mut discovered =
        discover_workspace_with_ref_overlay(&canonical_root, &reader, &virtual_overlay);

    let mut decode_reader = reader;
    decode_reader.set_source_encodings(discovered.scan.encodings.iter().cloned());

    let mut shared_files = 0usize;
    let mut blob_files = 0usize;
    let mut entries = Vec::with_capacity(discovered.files.len());
    for (path, language) in discovered.files {
        vlie_runtime::cancellation::checkpoint();
        if let Some(bytes) = files.get(&path) {
            blob_files += 1;
            let read = decode_reader.decode_bytes(&path, bytes);
            entries.push((path, language, Ok(read)));
            continue;
        }
        if let Some(shared) = working_tree.and_then(|wt| wt.get(&path))
            && shared.encoding == decode_reader.encoding_for(&path)
        {
            shared_files += 1;
            if let Some(handle) = &shared.shared {
                discovered
                    .scan
                    .shared_overrides
                    .insert(path.clone(), handle.clone());
            }
            entries.push((
                path,
                language,
                Ok(DiskRead::Loaded {
                    content: Arc::clone(&shared.content),
                    hash: shared.hash,
                    mtime: None,
                    undecodable: shared.undecodable.clone(),
                }),
            ));
            continue;
        }
        let read = decode_reader.read(&path);
        entries.push((path, language, read));
    }
    discovered.scan.discovered = entries;
    let bootstrap = apply_workspace_scan(db, vfs, discovered.scan);
    RefOverlayReport {
        bootstrap,
        shared_files,
        blob_files,
        removed_files,
    }
}
