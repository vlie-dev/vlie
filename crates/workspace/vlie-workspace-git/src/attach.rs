// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sibling worktree delta attach backed by
//! [`ContentInterner`](vlie_workspace::interner::ContentInterner).
//!
//! When a worktree attaches to a repository group that already has a warm
//! sibling, [`attach_sibling_workspace`] computes the worktree delta
//! (`worktree_delta_detailed`), populates the target VFS and Salsa
//! `SourceFile` inputs from the interner for unchanged files without reading
//! them from disk, and reads only files in the delta.

mod fast;
mod prepare;
/// Snapshot assembly and publication.
pub mod snapshot;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_core::{ContentHash, FileId, SnapshotIdentityError, SnapshotIdentityNamespace};
use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap::{BootstrapReport, FileSeed, apply_workspace_scan_with_interner};
use vlie_workspace::interner::{ContentInterner, InternerPartition, SessionRetention};

use self::fast::{FastAttachContext, apply_fast_attach};
use self::prepare::PreparedBody;
pub use self::prepare::{
    PreparedAttach, prepare_sibling_attach, prepare_sibling_attach_with_progress,
};
use self::snapshot::{
    FileMetaSnapshot, ScanTemplate, SiblingBaseBuild, SiblingFile, build_sibling_base,
    capture_scan_template, copy_keeper_rels, generated_root_rels,
};
pub use self::snapshot::{RefreshSiblingBaseArgs, refresh_sibling_base};

/// Immutable disk snapshot published by a loaded session so sibling worktrees
/// in the same `(TenantId, RepoGroupId)` can attach via delta.
///
/// Only on-disk file content is recorded here; open editor overlays are never
/// stored in a [`SiblingBase`].
pub struct SiblingBase {
    root: PathBuf,
    model_fingerprint: u64,
    relative_paths: Arc<[PathBuf]>,
    files: Vec<SiblingFile>,
    hashes: FxHashSet<ContentHash>,
    copy_keepers_rel: FxHashSet<PathBuf>,
    generated_roots_rel: Vec<PathBuf>,
    scan_template: Option<ScanTemplate>,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum SnapshotValidationError {
    #[error("sibling snapshot entry count ({files}) does not match path table ({paths})")]
    LengthMismatch { files: usize, paths: usize },
    #[error("sibling snapshot contains duplicate relative path {}", .0.display())]
    DuplicatePath(PathBuf),
    #[error(transparent)]
    Identity(#[from] SnapshotIdentityError),
}

impl SiblingBase {
    /// File metadata stored in publication order.
    pub fn files(&self) -> &[SiblingFile] {
        &self.files
    }

    /// Relative paths parallel to the stored file records.
    pub fn relative_paths(&self) -> &[PathBuf] {
        &self.relative_paths
    }

    /// Whether a compact scan template is available for fast rebase.
    pub fn has_scan_template(&self) -> bool {
        self.scan_template.is_some()
    }

    /// Replace the snapshot's file and path tables to simulate invalid persisted input.
    #[cfg(feature = "test-utils")]
    pub fn test_with_tables(&self, relative_paths: Vec<PathBuf>, files: Vec<SiblingFile>) -> Self {
        Self {
            root: self.root.clone(),
            model_fingerprint: self.model_fingerprint,
            relative_paths: Arc::from(relative_paths),
            files,
            hashes: self.hashes.clone(),
            copy_keepers_rel: self.copy_keepers_rel.clone(),
            generated_roots_rel: self.generated_roots_rel.clone(),
            scan_template: self.scan_template.clone(),
        }
    }

    /// Synthetic snapshot for publication-limit testing.
    #[cfg(feature = "test-utils")]
    pub fn test_snapshot(
        root: PathBuf,
        relative_paths: Vec<PathBuf>,
        files: Vec<SiblingFile>,
    ) -> Self {
        Self {
            root,
            model_fingerprint: 0,
            relative_paths: Arc::from(relative_paths),
            files,
            hashes: FxHashSet::default(),
            copy_keepers_rel: FxHashSet::default(),
            generated_roots_rel: Vec::new(),
            scan_template: None,
        }
    }

    /// Canonical root of the worktree that produced this base snapshot.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Number of primary disk files recorded in this base snapshot.
    #[must_use]
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Root-relative generated-source directories recorded by the project
    /// model and defaults for this base snapshot.
    #[must_use]
    pub fn generated_roots_rel(&self) -> &[PathBuf] {
        &self.generated_roots_rel
    }

    /// Validate that every preferred [`FileId`] recorded in this snapshot
    /// belongs to the supported, non-reserved, unique, file-count-bounded
    /// identity namespace.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotIdentityError`] if any preferred ID is invalid,
    /// reserved, out of range, too sparse for `file_count`, or duplicated.
    pub fn validate_identities(&self) -> Result<SnapshotIdentityNamespace, SnapshotIdentityError> {
        SnapshotIdentityNamespace::validate(
            self.files.len(),
            self.files.iter().map(|file| file.file_id),
        )
    }

    pub(super) fn validate_snapshot(
        &self,
    ) -> Result<SnapshotIdentityNamespace, SnapshotValidationError> {
        if self.files.len() != self.relative_paths.len() {
            return Err(SnapshotValidationError::LengthMismatch {
                files: self.files.len(),
                paths: self.relative_paths.len(),
            });
        }
        let mut seen_paths: FxHashSet<&Path> =
            FxHashSet::with_capacity_and_hasher(self.relative_paths.len(), Default::default());
        for rel in self.relative_paths.iter() {
            if !seen_paths.insert(rel.as_path()) {
                return Err(SnapshotValidationError::DuplicatePath(rel.clone()));
            }
        }
        Ok(self.validate_identities()?)
    }
}

/// Outcome of bootstrapping or delta-attaching a workspace with an interner.
pub struct AttachReport {
    /// Standard workspace bootstrap report.
    pub bootstrap: BootstrapReport,
    /// Published disk-only snapshot for future siblings in the same group, or
    /// `None` if the workspace could not be represented within
    /// [`SnapshotIdentityNamespace`].
    pub sibling_base: Option<Arc<SiblingBase>>,
    /// Per-session retention table keeping interned entries alive.
    pub retention: SessionRetention,
    /// Delta size (`added + modified + deleted`) when attached to a warm
    /// sibling, or `None` on a cold load.
    pub delta_files: Option<usize>,
    /// Files populated directly from the interner without reading from disk.
    pub interned_hits: usize,
    /// Files read from disk during this load or attach.
    pub disk_reads: usize,
    /// Indexed files whose interned entry did not already hold a cached
    /// `ItemTree` when installed (only delta files on a warm sibling attach).
    pub uncached_files: Vec<FileId>,
}

/// Install a [`PreparedAttach`] onto `db` and `vfs` without performing disk I/O.
pub fn apply_prepared_attach(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    prepared: PreparedAttach,
    interner: &ContentInterner,
) -> AttachReport {
    let PreparedAttach {
        root,
        body,
        delta_files,
        interned_hits,
        disk_reads,
        partition,
    } = prepared;
    match body {
        PreparedBody::Fast(fast) => apply_fast_attach(
            db,
            vfs,
            *fast,
            FastAttachContext {
                workspace_root: root,
                delta_files,
                interned_hits,
                disk_reads,
                partition,
            },
        ),
        PreparedBody::Scan(scan) => {
            let scan = *scan;
            let template = capture_scan_template(&root, &scan);
            let generated_roots_rel = generated_root_rels(&root, &scan.modules);
            let copy_keepers_rel = copy_keeper_rels(&root, &scan.copy_keepers);
            let model_fingerprint = scan.model_fingerprint;
            let file_meta = FileMetaSnapshot::from_scan(&scan);
            let mut retention = SessionRetention::new(partition);
            let (bootstrap, interned_by_id) = apply_workspace_scan_with_interner(
                db,
                vfs,
                scan,
                Some((interner, partition, &mut retention)),
            );
            let sibling_base = build_sibling_base(SiblingBaseBuild {
                root,
                model_fingerprint,
                vfs,
                files_indexed: &bootstrap.files_indexed,
                interned_by_id: &interned_by_id,
                meta: &file_meta,
                copy_keepers_rel,
                generated_roots_rel,
                scan_template: template,
            });
            let uncached_files: Vec<FileId> = bootstrap
                .files_indexed
                .iter()
                .copied()
                .filter(|&id| {
                    interned_by_id
                        .get(&vfs.file_of(id))
                        .is_none_or(|entry| !entry.has_item_tree(vfs.file_path(id)))
                })
                .collect();
            AttachReport {
                bootstrap,
                sibling_base,
                retention,
                delta_files,
                interned_hits,
                disk_reads,
                uncached_files,
            }
        }
    }
}

/// Cold bootstrap that interns every loaded source file into `interner`,
/// attaches [`vlie_salsa::SharedContent`] to each `SourceFile`, and publishes a
/// [`SiblingBase`].
pub fn bootstrap_workspace_interned(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    workspace_root: &Path,
    interner: &ContentInterner,
    partition: InternerPartition,
) -> AttachReport {
    let reader = vfs.disk_reader();
    let prepared =
        prepare_sibling_attach(workspace_root, &reader, None, interner, partition, || {});
    apply_prepared_attach(db, vfs, prepared, interner)
}

/// Attach a sibling worktree at `workspace_root` to warm sibling `base`,
/// sharing unchanged texts, item trees, and word filters through `interner`.
pub fn attach_sibling_workspace(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    base: &SiblingBase,
    workspace_root: &Path,
    interner: &ContentInterner,
    partition: InternerPartition,
) -> AttachReport {
    let reader = vfs.disk_reader();
    let prepared = prepare_sibling_attach(
        workspace_root,
        &reader,
        Some(base),
        interner,
        partition,
        || {},
    );
    apply_prepared_attach(db, vfs, prepared, interner)
}
