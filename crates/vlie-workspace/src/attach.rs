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
use std::time::SystemTime;

use rustc_hash::FxHashSet;
use vlie_common::{
    ContentHash, FileId, SnapshotIdentityError, SnapshotIdentityNamespace, Undecodable,
};
use vlie_salsa::VlieDatabase;
use vlie_vfs::{SourceEncoding, Vfs};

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
use crate::bootstrap::{BootstrapReport, apply_workspace_scan_with_interner};
use crate::interner::{ContentInterner, InternedFile, InternerPartition, SessionRetention};

/// Per-file seed reused from a warm sibling during discovery and read.
pub(crate) struct FileSeed {
    pub(crate) file_id: FileId,
    pub(crate) encoding: SourceEncoding,
    pub(crate) hash: ContentHash,
    pub(crate) undecodable: Option<Arc<Undecodable>>,
    pub(crate) target_mtime: Option<SystemTime>,
    pub(crate) interned: Arc<InternedFile>,
    pub(crate) known_canonical: bool,
}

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

    use rustc_hash::FxHashMap;
    use vlie_salsa::VlieDatabase;

    use super::*;
    use crate::interner::TenantId;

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

    #[test]
    fn sibling_attach_shares_unchanged_texts_item_trees_and_reads_only_delta() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
        for i in 0..20 {
            fs::write(
                base_dir.join(format!("src/main/java/p/C{i}.java")),
                format!("package p;\npublic class C{i} {{ int x = {i}; }}\n"),
            )
            .unwrap();
        }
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
        fs::write(
            sibling_dir.join("src/main/java/p/C3.java"),
            "package p;\npublic class C3 { int y = 99; }\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let group = vlie_project::repo_group_id(&base_dir);
        assert_eq!(group, vlie_project::repo_group_id(&sibling_dir));
        let partition = InternerPartition::new(TenantId::LOCAL, group);

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        assert_eq!(report_a.delta_files, None);
        assert_eq!(report_a.disk_reads, 20);
        // Populate ItemTrees in worktree A.
        let mut trees_a = FxHashMap::default();
        for &id in &report_a.bootstrap.files_indexed {
            let sf = db_a.lookup_file(id).unwrap();
            let tree = vlie_def::queries::item_tree(&db_a, sf).clone();
            trees_a.insert(id, tree);
        }

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.delta_files, Some(1));
        assert_eq!(report_b.interned_hits, 19);
        assert_eq!(report_b.disk_reads, 1);

        let stats = interner.partition_stats(partition);
        assert_eq!(stats.live_entries, 21);
        assert_eq!(stats.shared_entries, 19);

        // Verify exact Arc<str> and Arc<ItemTree> pointer sharing for unchanged files,
        // and isolation for the modified file.
        let mut shared_text_count = 0;
        let mut shared_tree_count = 0;
        for &id in &report_b.bootstrap.files_indexed {
            let sf_b = db_b.lookup_file(id).unwrap();
            let sf_a = db_a.lookup_file(id).unwrap();
            let tree_b = vlie_def::queries::item_tree(&db_b, sf_b).clone();
            if sf_b.path(&db_b).ends_with("C3.java") {
                assert!(!Arc::ptr_eq(sf_a.content(&db_a), sf_b.content(&db_b)));
                assert!(!Arc::ptr_eq(&trees_a[&id], &tree_b));
                assert!(sf_b.content(&db_b).contains("int y = 99"));
                assert!(sf_a.content(&db_a).contains("int x = 3"));
            } else {
                assert!(Arc::ptr_eq(sf_a.content(&db_a), sf_b.content(&db_b)));
                assert!(Arc::ptr_eq(&trees_a[&id], &tree_b));
                shared_text_count += 1;
                shared_tree_count += 1;
            }
        }
        assert_eq!(shared_text_count, 19);
        assert_eq!(shared_tree_count, 19);

        // Drop worktree B completely and verify unique entry is reclaimed.
        drop(report_b);
        drop(db_b);
        drop(vfs_b);
        assert_eq!(interner.prune(partition), 1);
        let after = interner.partition_stats(partition);
        assert_eq!(after.live_entries, 20);
        assert_eq!(after.shared_entries, 0);
    }

    #[test]
    fn sibling_attach_discovers_target_only_generated_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
        fs::write(base_dir.join(".gitignore"), "target/\n").unwrap();
        fs::write(
            base_dir.join("src/main/java/p/Main.java"),
            "package p; class Main {}\n",
        )
        .unwrap();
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
        fs::create_dir_all(sibling_dir.join("target/generated-sources/p")).unwrap();
        fs::write(
            sibling_dir.join("target/generated-sources/p/Gen.java"),
            "package p; class Gen {}\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        assert_eq!(report_a.bootstrap.files_indexed.len(), 1);

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.bootstrap.files_indexed.len(), 2);
        assert_eq!(report_b.interned_hits, 1);
        assert_eq!(report_b.disk_reads, 1);
    }

    #[test]
    fn sibling_attach_handles_added_and_deleted_files_without_rereading_unchanged() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
        for i in 0..10 {
            fs::write(
                base_dir.join(format!("src/main/java/p/C{i}.java")),
                format!("package p;\npublic class C{i} {{}}\n"),
            )
            .unwrap();
        }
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
        fs::remove_file(sibling_dir.join("src/main/java/p/C2.java")).unwrap();
        fs::write(
            sibling_dir.join("src/main/java/p/Added.java"),
            "package p;\npublic class Added {}\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        let mut trees_a = FxHashMap::default();
        for &id in &report_a.bootstrap.files_indexed {
            let sf = db_a.lookup_file(id).unwrap();
            trees_a.insert(id, vlie_def::queries::item_tree(&db_a, sf).clone());
        }

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.delta_files, Some(2));
        assert_eq!(report_b.interned_hits, 9);
        assert_eq!(report_b.disk_reads, 1);
        assert_eq!(report_b.bootstrap.files_indexed.len(), 10);

        let mut shared_trees = 0;
        for &id in &report_b.bootstrap.files_indexed {
            let sf_b = db_b.lookup_file(id).unwrap();
            if sf_b.path(&db_b).ends_with("Added.java") {
                continue;
            }
            let tree_b = vlie_def::queries::item_tree(&db_b, sf_b).clone();
            assert!(
                Arc::ptr_eq(&trees_a[&id], &tree_b),
                "unchanged file preserved FileId and Arc<ItemTree>"
            );
            shared_trees += 1;
        }
        assert_eq!(shared_trees, 9);
    }

    #[test]
    fn sibling_attach_indexes_file_committed_in_base_after_base_loaded() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src")).unwrap();
        for i in 0..6 {
            fs::write(
                base_dir.join(format!("src/C{i}.java")),
                format!("public class C{i} {{}}\n"),
            )
            .unwrap();
        }
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));
        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        assert_eq!(report_a.bootstrap.files_indexed.len(), 6);

        // Commit a 7th file in base AFTER base's session loaded, then create a
        // linked worktree. Both base and sibling now contain C6.java identically
        // so `worktree_delta` reports it as unchanged, yet base's snapshot lacks it.
        fs::write(base_dir.join("src/C6.java"), "public class C6 {}\n").unwrap();
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "add C6"]);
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

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.bootstrap.files_indexed.len(), 7);
        assert_eq!(report_b.interned_hits, 6);
        assert_eq!(report_b.disk_reads, 1);
        assert!(vfs_b.lookup(&sibling_dir.join("src/C6.java")).is_some());
    }

    #[test]
    fn sibling_attach_indexes_gitignored_source_present_only_in_sibling() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src")).unwrap();
        fs::write(base_dir.join(".gitignore"), "src/Local.java\n").unwrap();
        for i in 0..6 {
            fs::write(
                base_dir.join(format!("src/C{i}.java")),
                format!("public class C{i} {{}}\n"),
            )
            .unwrap();
        }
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
        // Create an ignored source file only in the sibling worktree.
        fs::write(
            sibling_dir.join("src/Local.java"),
            "public class Local { int bad() { return \"nope\"; } }\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));
        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        assert_eq!(report_a.bootstrap.files_indexed.len(), 6);

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.bootstrap.files_indexed.len(), 7);
        assert_eq!(report_b.interned_hits, 6);
        assert_eq!(report_b.disk_reads, 1);
        assert!(vfs_b.lookup(&sibling_dir.join("src/Local.java")).is_some());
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
            let model: vlie_project::ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": 4,
                "build_system": "gradle",
                "working_set": working_set,
                "modules": [
                    {"id": ":core", "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}]},
                    {"id": ":web", "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}]}
                ]
            }))
            .unwrap();
            vlie_project::write_project_config(root, &model).unwrap();
        };
        write_model(&base_dir, &[":web"]);
        write_model(&sibling_dir, &[":web"]);
        fs::write(
            sibling_dir.join("core/src/Core.java"),
            "class Core { int updated = 1; }\n",
        )
        .unwrap();

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));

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
    fn sibling_attach_falls_back_when_two_modified_files_share_new_content() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
        fs::write(
            base_dir.join("src/main/java/p/A.java"),
            "package p; class A {}\n",
        )
        .unwrap();
        fs::write(
            base_dir.join("src/main/java/p/B.java"),
            "package p; class B {}\n",
        )
        .unwrap();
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

        let interner = ContentInterner::new();
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));
        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);

        // Both modified files in the sibling take the exact same new content.
        let shared = "package p; class Duplicate {}\n";
        fs::write(sibling_dir.join("src/main/java/p/A.java"), shared).unwrap();
        fs::write(sibling_dir.join("src/main/java/p/B.java"), shared).unwrap();

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            report_a.sibling_base.as_deref().unwrap(),
            &sibling_dir,
            &interner,
            partition,
        );

        // Compare against a fresh cold bootstrap of the sibling worktree.
        let mut db_cold = VlieDatabase::new();
        let mut vfs_cold = Vfs::new();
        let report_cold = crate::bootstrap_workspace(&mut db_cold, &mut vfs_cold, &sibling_dir);
        assert_eq!(
            report_b.bootstrap.files_indexed.len(),
            report_cold.files_indexed.len()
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
        let partition =
            InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&base_dir));
        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        // Populate ItemTree in interner for A.java only.
        let a_id = vfs_a.lookup(&base_dir.join("src/A.java")).unwrap();
        let sf_a = db_a.lookup_file(a_id).unwrap();
        let _ = vlie_def::queries::item_tree(&db_a, sf_a);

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
