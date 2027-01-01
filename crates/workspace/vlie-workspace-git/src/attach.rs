// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sibling worktree delta attach backed by [`ContentInterner`].
//!
//! When a worktree attaches to a repository group that already has a warm
//! sibling, [`attach_sibling_workspace`] computes the worktree delta
//! (`worktree_delta_detailed`), populates the target VFS and Salsa
//! `SourceFile` inputs from the interner for unchanged files without reading
//! them from disk, and reads only files in the delta.

mod fast;
mod prepare;
mod snapshot;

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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use vlie_salsa::VlieDatabase;

    use super::*;
    use vlie_workspace::interner::TenantId;

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed: {status}");
    }

    /// REQ-9907: fast sibling attach runs `try_fast_rebase_attach` and
    /// propagates the target root's restricted `WorkingSet` and per-file
    /// `RootModules` into `BootstrapReport`.
    #[test]
    fn fast_sibling_attach_preserves_target_working_set_and_file_modules() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("core/src")).unwrap();
        fs::create_dir_all(base_dir.join("web/src")).unwrap();
        fs::create_dir_all(base_dir.join("scratch")).unwrap();
        fs::write(base_dir.join(".gitignore"), ".vlie/\n").unwrap();
        fs::write(base_dir.join("core/src/Core.java"), "class Core {}\n").unwrap();
        fs::write(base_dir.join("web/src/Web.java"), "class Web {}\n").unwrap();
        fs::write(base_dir.join("scratch/Extra.java"), "class Extra {}\n").unwrap();
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);
        git(
            &base_dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                sibling_dir.to_str().unwrap(),
            ],
        );

        let write_model = |root: &Path, working_set: &[&str]| {
            let model: vlie_project_model::ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": 4,
                "build_system": "gradle",
                "working_set": working_set,
                "modules": [
                    {"id": ":core", "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}]},
                    {"id": ":web", "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}]}
                ]
            }))
            .unwrap();
            vlie_sync_core::write_project_config(root, &model).unwrap();
        };
        write_model(&base_dir, &[":web"]);
        write_model(&sibling_dir, &[":web"]);
        fs::write(
            sibling_dir.join("core/src/Core.java"),
            "class Core { int updated = 1; }\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let partition = InternerPartition::new(
            TenantId::LOCAL,
            vlie_project_model::repo_group_id(&base_dir),
        );

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        assert_eq!(report_a.bootstrap.working_set.patterns(), &[":web"]);

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let reader_b = vfs_b.disk_reader();
        let prepared = prepare_sibling_attach(
            &sibling_dir,
            &reader_b,
            report_a.sibling_base.as_deref(),
            &interner,
            partition,
            || {},
        );
        assert!(
            matches!(prepared.body, PreparedBody::Fast(_)),
            "expected fast sibling attach path to run"
        );
        let report_b = apply_prepared_attach(&mut db_b, &mut vfs_b, prepared, &interner);
        assert!(!report_b.bootstrap.working_set.is_unrestricted());
        assert_eq!(report_b.bootstrap.working_set.patterns(), &[":web"]);
        assert_eq!(
            report_b
                .bootstrap
                .working_set
                .matched_modules()
                .unwrap()
                .collect::<Vec<_>>(),
            vec![":web"]
        );
        assert!(report_b.bootstrap.working_set.includes_module(Some(":web")));
        assert!(
            !report_b
                .bootstrap
                .working_set
                .includes_module(Some(":core"))
        );
        assert!(!report_b.bootstrap.working_set.includes_module(None));

        let core_id = vfs_b
            .lookup(&sibling_dir.join("core/src/Core.java"))
            .unwrap();
        let web_id = vfs_b.lookup(&sibling_dir.join("web/src/Web.java")).unwrap();
        let extra_id = vfs_b
            .lookup(&sibling_dir.join("scratch/Extra.java"))
            .unwrap();
        assert_eq!(
            report_b.bootstrap.file_modules.module_of(core_id),
            Some(Some(":core"))
        );
        assert_eq!(
            report_b.bootstrap.file_modules.module_of(web_id),
            Some(Some(":web"))
        );
        assert_eq!(
            report_b.bootstrap.file_modules.module_of(extra_id),
            Some(None)
        );
    }

    #[test]
    fn prepared_scan_uncached_read_files_skips_interned_item_trees() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src")).unwrap();
        fs::write(base_dir.join("src/A.java"), "class A {}\n").unwrap();
        fs::write(base_dir.join("src/B.java"), "class B {}\n").unwrap();
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);
        git(
            &base_dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                sibling_dir.to_str().unwrap(),
            ],
        );
        // An added file in the sibling forces `PreparedBody::Scan` with seeded
        // unchanged entries from `report_a.sibling_base`.
        fs::write(sibling_dir.join("src/C.java"), "class C {}\n").unwrap();

        let interner = ContentInterner::new();
        let partition = InternerPartition::new(
            TenantId::LOCAL,
            vlie_project_model::repo_group_id(&base_dir),
        );
        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        // Populate ItemTree in interner for A.java only.
        let a_id = vfs_a.lookup(&base_dir.join("src/A.java")).unwrap();
        let sf_a = db_a.lookup_file(a_id).unwrap();
        let _ = vlie_item_tree::queries::item_tree(&db_a, sf_a);

        let vfs_b = Vfs::new();
        let reader = vfs_b.disk_reader();
        let prepared = prepare_sibling_attach(
            &sibling_dir,
            &reader,
            Some(report_a.sibling_base.as_deref().unwrap()),
            &interner,
            partition,
            || {},
        );
        assert!(matches!(prepared.body, PreparedBody::Scan(_)));
        let uncached = prepared.uncached_read_files();
        assert_eq!(uncached.len(), 2, "{uncached:?}");
        assert!(
            !uncached.iter().any(|f| f.path.ends_with("A.java")),
            "cached ItemTree entry must be omitted: {uncached:?}"
        );
    }
}
