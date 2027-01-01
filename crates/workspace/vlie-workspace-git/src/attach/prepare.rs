// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Off-main-loop sibling attach preparation and snapshot validation.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_vfs::{DiskReader, Vfs};

use super::fast::{FastAttach, FastRebaseArgs, try_fast_rebase_attach};
use super::snapshot::{SeededDiscoveryArgs, scan_target_generated, seeded_discovery_scan};
use super::{FileSeed, SiblingBase};
use crate::delta::{is_build_delta_path, worktree_delta_detailed};
use vlie_workspace::bootstrap::{WorkspaceScan, discover_workspace_for_read, map_language};
use vlie_workspace::interner::{ContentInterner, InternerPartition};

pub(super) enum PreparedBody {
    Scan(Box<WorkspaceScan>),
    Fast(Box<FastAttach>),
}

/// Off-main-loop scan prepared for [`super::apply_prepared_attach`].
pub struct PreparedAttach {
    /// Target canonical root.
    pub root: PathBuf,
    pub(super) body: PreparedBody,
    /// Delta size (`added + modified + deleted`) when attached to a warm
    /// sibling, or `None` on a cold scan.
    pub delta_files: Option<usize>,
    /// Files populated from the interner without reading from disk.
    pub interned_hits: usize,
    /// Files read from disk during preparation.
    pub disk_reads: usize,
    pub(super) partition: InternerPartition,
}

impl PreparedAttach {
    /// Fingerprint of the project model captured during preparation.
    #[must_use]
    pub fn model_fingerprint(&self) -> u64 {
        match &self.body {
            PreparedBody::Scan(scan) => scan.model_fingerprint(),
            PreparedBody::Fast(fast) => fast.model_fingerprint,
        }
    }

    /// Number of primary files prepared for installation.
    #[must_use]
    pub fn file_count(&self) -> usize {
        match &self.body {
            PreparedBody::Scan(scan) => scan.discovered.len(),
            PreparedBody::Fast(fast) => fast.files.len(),
        }
    }

    /// Every file and compilation view prepared for installation, so callers
    /// can register checkout holds on a shared workspace store.
    #[must_use]
    pub fn read_files(&self) -> Vec<vlie_workspace::bootstrap::ReadFile> {
        match &self.body {
            PreparedBody::Scan(scan) => scan.read_files(),
            PreparedBody::Fast(fast) => fast
                .files
                .iter()
                .enumerate()
                .map(|(idx, file)| {
                    let target_path = self.root.join(&fast.relative_paths[idx]);
                    let target_path = if file.known_canonical {
                        target_path
                    } else {
                        Vfs::canonical_path(&target_path)
                    };
                    vlie_workspace::bootstrap::ReadFile {
                        path: vlie_core::logical_path(&target_path),
                        compilation: file.compilation.clone(),
                        language: map_language(file.language),
                        content_hash: file.hash,
                    }
                })
                .collect(),
        }
    }

    /// Store entries for files whose interned artifact does not already hold an
    /// in-memory `ItemTree`.
    #[must_use]
    pub fn uncached_read_files(&self) -> Vec<vlie_workspace::bootstrap::ReadFile> {
        match &self.body {
            PreparedBody::Scan(scan) => scan.uncached_read_files(),
            PreparedBody::Fast(fast) => fast
                .files
                .iter()
                .enumerate()
                .filter_map(|(idx, file)| {
                    let target_path = self.root.join(&fast.relative_paths[idx]);
                    let target_path = if file.known_canonical {
                        target_path
                    } else {
                        Vfs::canonical_path(&target_path)
                    };
                    if file.interned.has_item_tree(&target_path) {
                        return None;
                    }
                    Some(vlie_workspace::bootstrap::ReadFile {
                        path: vlie_core::logical_path(&target_path),
                        compilation: file.compilation.clone(),
                        language: map_language(file.language),
                        content_hash: file.hash,
                    })
                })
                .collect(),
        }
    }
}

/// Prepare a workspace scan off the database writer thread, attaching via
/// `base` when a warm sibling exists in `partition` and reading only delta
/// files from disk.
pub fn prepare_sibling_attach(
    workspace_root: &Path,
    reader: &DiskReader,
    base: Option<&SiblingBase>,
    interner: &ContentInterner,
    partition: InternerPartition,
    on_file: impl FnMut(),
) -> PreparedAttach {
    prepare_sibling_attach_with_progress(
        workspace_root,
        reader,
        base,
        interner,
        partition,
        |_| {},
        on_file,
    )
}

/// Like [`prepare_sibling_attach`], calling `on_total` once the workspace file
/// count is known and `on_file` as each file is prepared so callers such as
/// the language server can report incremental progress (`REQ-8808`).
pub fn prepare_sibling_attach_with_progress(
    workspace_root: &Path,
    reader: &DiskReader,
    base: Option<&SiblingBase>,
    interner: &ContentInterner,
    partition: InternerPartition,
    on_total: impl FnOnce(usize),
    mut on_file: impl FnMut(),
) -> PreparedAttach {
    let canonical_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let validated_base = base.and_then(|base| match base.validate_snapshot() {
        Ok(namespace) => Some((base, namespace)),
        Err(error) => {
            tracing::warn!(
                root = %base.root.display(),
                %error,
                "rejected corrupted sibling snapshot; rebuilding via cold discovery"
            );
            None
        }
    });
    if let Some((base, namespace)) = validated_base {
        let base_rels: FxHashSet<&Path> =
            base.relative_paths.iter().map(PathBuf::as_path).collect();
        // Run the target source-root subset check concurrently with
        // `worktree_delta_detailed` when the fast path is eligible so verifying
        // Git-ignored target-only sources adds zero wall-clock latency.
        let check_unlisted_in_parallel =
            base.scan_template.is_some() && base.copy_keepers_rel.is_empty();
        let (delta_result, parallel_unlisted) = std::thread::scope(|scope| {
            let unlisted_handle = check_unlisted_in_parallel.then(|| {
                scope.spawn(|| {
                    let template = base.scan_template.as_ref()?;
                    let rebased = template.layout_header.rebase_header(
                        &base.root,
                        &canonical_root,
                        std::collections::BTreeMap::new(),
                    )?;
                    Some(rebased.has_unlisted_source(&canonical_root, reader, &base_rels))
                })
            });
            let delta_result =
                worktree_delta_detailed(&base.root, &canonical_root, &base.relative_paths);
            let unlisted = unlisted_handle.and_then(|h| {
                h.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            });
            (delta_result, unlisted)
        });
        if let Ok(detailed) = delta_result {
            let mut delta_set: FxHashSet<PathBuf> = FxHashSet::default();
            let mut build_changed = false;
            for rel in detailed
                .delta
                .added
                .iter()
                .chain(&detailed.delta.modified)
                .chain(&detailed.delta.deleted)
            {
                if is_build_delta_path(rel) {
                    build_changed = true;
                }
                delta_set.insert(rel.clone());
            }
            let (extra_generated, generated_had_unread) =
                scan_target_generated(&canonical_root, &base.generated_roots_rel, &base_rels);
            for rel in &extra_generated {
                delta_set.insert(rel.clone());
            }
            let delta_files = delta_set.len();

            // If `detailed.unchanged` contains a source file that was not in
            // `base.files` (for example a file committed in the base after its
            // session loaded), fall back to seeded discovery so it is indexed.
            let base_missing_unchanged_source = detailed.unchanged.keys().any(|rel| {
                vlie_workspace::layout::walked_language(rel).is_some()
                    && !base_rels.contains(rel.as_path())
            });

            let can_fast_rebase = !build_changed
                && detailed.delta.added.is_empty()
                && detailed.delta.deleted.is_empty()
                && extra_generated.is_empty()
                && !generated_had_unread
                && !base_missing_unchanged_source
                && parallel_unlisted == Some(false)
                && base.copy_keepers_rel.is_empty()
                && base.scan_template.is_some();

            let (body, interned_hits, disk_reads) = if can_fast_rebase
                && let Some((fast, hits, reads)) = try_fast_rebase_attach(&FastRebaseArgs {
                    base,
                    namespace,
                    target_root: &canonical_root,
                    reader,
                    modified_rels: &detailed.delta.modified,
                    unchanged: &detailed.unchanged,
                    interner,
                    partition,
                }) {
                let count = fast.files.len();
                on_total(count);
                for _ in 0..count {
                    on_file();
                }
                (PreparedBody::Fast(Box::new(fast)), hits, reads)
            } else {
                let modified_set: FxHashSet<&Path> = detailed
                    .delta
                    .modified
                    .iter()
                    .map(PathBuf::as_path)
                    .collect();
                let mut seeds: FxHashMap<PathBuf, FileSeed> =
                    FxHashMap::with_capacity_and_hasher(base.files.len(), Default::default());
                for (idx, file) in base.files.iter().enumerate() {
                    let rel = base.relative_paths[idx].as_path();
                    if modified_set.contains(rel) {
                        continue;
                    }
                    if let Some(stats) = detailed.unchanged.get(rel)
                        && stats.base_mtime.is_some()
                        && stats.base_mtime == file.disk_mtime
                        && !stats.target_symlink
                    {
                        seeds.insert(
                            canonical_root.join(rel),
                            FileSeed {
                                file_id: file.file_id,
                                encoding: file.encoding.clone(),
                                hash: file.hash,
                                undecodable: file.undecodable.clone(),
                                target_mtime: stats.target_mtime,
                                interned: Arc::clone(&file.interned),
                                known_canonical: true,
                            },
                        );
                    }
                }
                let (scan, hits, reads) = seeded_discovery_scan(
                    &SeededDiscoveryArgs {
                        target_root: &canonical_root,
                        reader,
                        seeds: &seeds,
                        base_namespace: namespace,
                        interner,
                        partition,
                    },
                    on_total,
                    on_file,
                );
                (PreparedBody::Scan(Box::new(scan)), hits, reads)
            };
            return PreparedAttach {
                root: canonical_root,
                body,
                delta_files: Some(delta_files),
                interned_hits,
                disk_reads,
                partition,
            };
        }
    }

    let discovered = discover_workspace_for_read(&canonical_root, reader);
    let disk_reads = discovered.file_count();
    on_total(disk_reads);
    let scan = discovered.read(reader, on_file);
    PreparedAttach {
        root: canonical_root,
        body: PreparedBody::Scan(Box::new(scan)),
        delta_files: None,
        interned_hits: 0,
        disk_reads,
        partition,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;

    use rustc_hash::FxHashMap;
    use vlie_core::{FileId, SnapshotIdentityNamespace};
    use vlie_salsa::VlieDatabase;
    use vlie_vfs::Vfs;

    use super::super::snapshot::SiblingFile;
    use super::super::{
        SiblingBase, apply_prepared_attach, attach_sibling_workspace, bootstrap_workspace_interned,
    };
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

    pub(in super::super) fn clone_base_with(
        base: &SiblingBase,
        mutate: impl FnOnce(&mut Vec<PathBuf>, &mut Vec<SiblingFile>),
    ) -> SiblingBase {
        let mut relative_paths = base.relative_paths.to_vec();
        let mut files: Vec<SiblingFile> = base
            .files
            .iter()
            .map(|f| SiblingFile {
                file_id: f.file_id,
                language: f.language,
                encoding: f.encoding.clone(),
                hash: f.hash,
                undecodable: f.undecodable.clone(),
                disk_mtime: f.disk_mtime,
                interned: Arc::clone(&f.interned),
                version: f.version,
                module: f.module.clone(),
                compilation: f.compilation.clone(),
                classpath_incomplete: f.classpath_incomplete,
                trusted: f.trusted,
            })
            .collect();
        mutate(&mut relative_paths, &mut files);
        SiblingBase {
            root: base.root.clone(),
            model_fingerprint: base.model_fingerprint,
            relative_paths: Arc::from(relative_paths),
            files,
            hashes: base.hashes.clone(),
            copy_keepers_rel: base.copy_keepers_rel.clone(),
            generated_roots_rel: base.generated_roots_rel.clone(),
            scan_template: base.scan_template.clone(),
        }
    }

    pub(in super::super) fn setup_worktrees(
        tmp: &Path,
        file_count: usize,
        siblings: &[&str],
    ) -> (PathBuf, Vec<PathBuf>) {
        let base_dir = tmp.join("base");
        fs::create_dir_all(base_dir.join("src/main/java/p")).unwrap();
        for i in 0..file_count {
            fs::write(
                base_dir.join(format!("src/main/java/p/C{i}.java")),
                format!("package p;\npublic class C{i} {{ int v = {i}; }}\n"),
            )
            .unwrap();
        }
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);

        let mut sibling_dirs = Vec::with_capacity(siblings.len());
        for name in siblings {
            let dir = tmp.join(name);
            git(
                &base_dir,
                &["worktree", "add", "-q", "--detach", dir.to_str().unwrap()],
            );
            sibling_dirs.push(dir);
        }
        (base_dir, sibling_dirs)
    }

    #[test]
    fn malformed_sibling_snapshots_are_rejected_and_recovered_via_cold_discovery() {
        let tmp = tempfile::tempdir().unwrap();
        let (base_dir, siblings) = setup_worktrees(tmp.path(), 4, &["sib-b", "sib-c"]);
        let interner = ContentInterner::new();
        let partition = InternerPartition::new(
            TenantId::LOCAL,
            vlie_project_model::repo_group_id(&base_dir),
        );

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        let base_a = report_a.sibling_base.expect("valid base");

        let too_sparse = SnapshotIdentityNamespace::max_id_exclusive(4);
        let corrupted_cases: Vec<(&str, SiblingBase)> = vec![
            (
                "invalid FileId::INVALID",
                clone_base_with(&base_a, |_, files| {
                    files[0].file_id = FileId::INVALID;
                }),
            ),
            (
                "reserved high-bit FileId",
                clone_base_with(&base_a, |_, files| {
                    files[1].file_id = FileId::new(FileId::RESERVED_BIT | 3);
                }),
            ),
            (
                "out of supported snapshot range",
                clone_base_with(&base_a, |_, files| {
                    files[2].file_id = FileId::new(SnapshotIdentityNamespace::MAX_FILE_ID + 1);
                }),
            ),
            (
                "overly sparse relative to file_count",
                clone_base_with(&base_a, |_, files| {
                    files[3].file_id = FileId::new(too_sparse);
                }),
            ),
            (
                "duplicate preferred FileId",
                clone_base_with(&base_a, |_, files| {
                    files[1].file_id = files[0].file_id;
                }),
            ),
            (
                "mismatched paths and files lengths",
                clone_base_with(&base_a, |paths, _| {
                    paths.pop();
                }),
            ),
            (
                "duplicate relative path",
                clone_base_with(&base_a, |paths, _| {
                    paths[1] = paths[0].clone();
                }),
            ),
        ];

        for (label, corrupt) in corrupted_cases {
            let mut db_b = VlieDatabase::new();
            let mut vfs_b = Vfs::new();
            let report_b = attach_sibling_workspace(
                &mut db_b,
                &mut vfs_b,
                &corrupt,
                &siblings[0],
                &interner,
                partition,
            );
            assert_eq!(report_b.delta_files, None, "case: {label}");
            assert_eq!(report_b.interned_hits, 0, "case: {label}");
            assert_eq!(report_b.disk_reads, 4, "case: {label}");
            assert_eq!(
                report_b.bootstrap.files_indexed,
                (0..4).map(FileId::new).collect::<Vec<_>>(),
                "case: {label}"
            );
            let rebuilt_base = report_b.sibling_base.expect("rebuilt valid snapshot");
            assert!(rebuilt_base.validate_identities().is_ok(), "case: {label}");

            let mut trees_b = FxHashMap::default();
            for &id in &report_b.bootstrap.files_indexed {
                let sf = db_b.lookup_file(id).unwrap();
                trees_b.insert(id, vlie_item_tree::queries::item_tree(&db_b, sf).clone());
            }

            let mut db_c = VlieDatabase::new();
            let mut vfs_c = Vfs::new();
            let reader_c = vfs_c.disk_reader();
            let prepared_c = prepare_sibling_attach(
                &siblings[1],
                &reader_c,
                Some(&rebuilt_base),
                &interner,
                partition,
                || {},
            );
            assert!(
                matches!(prepared_c.body, PreparedBody::Fast(_)),
                "case: {label}"
            );
            let report_c = apply_prepared_attach(&mut db_c, &mut vfs_c, prepared_c, &interner);
            assert_eq!(report_c.delta_files, Some(0), "case: {label}");
            assert_eq!(report_c.interned_hits, 4, "case: {label}");
            assert_eq!(report_c.disk_reads, 0, "case: {label}");
            for &id in &report_c.bootstrap.files_indexed {
                let sf_c = db_c.lookup_file(id).unwrap();
                let tree_c = vlie_item_tree::queries::item_tree(&db_c, sf_c).clone();
                assert!(Arc::ptr_eq(&trees_b[&id], &tree_c), "case: {label}");
            }
        }
    }

    #[test]
    fn sparse_sibling_attach_preserves_kotlin_multi_compilation_views_and_salsa_placement() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        fs::create_dir_all(base_dir.join("src/commonMain/kotlin/p")).unwrap();
        fs::create_dir_all(base_dir.join("src/jvmMain/kotlin/p")).unwrap();
        fs::write(base_dir.join(".gitignore"), ".vlie/\n").unwrap();
        fs::write(
            base_dir.join("src/commonMain/kotlin/p/Shared.kt"),
            "package p\nclass Shared { fun value(): Int = 1 }\n",
        )
        .unwrap();
        fs::write(
            base_dir.join("src/jvmMain/kotlin/p/JvmOnly.kt"),
            "package p\nclass JvmOnly { fun use(s: Shared): Int = s.value() }\n",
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

        let write_kmp_model = |root: &Path| {
            let model: vlie_project_model::ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": 4,
                "build_system": "gradle",
                "modules": [{
                    "id": ":kmp",
                    "source_roots": [
                        { "path": "src/commonMain/kotlin", "kind": "source", "language": "kotlin" },
                        { "path": "src/jvmMain/kotlin", "kind": "source", "language": "kotlin" }
                    ],
                    "compilations": [
                        { "name": "commonMain", "target_platform": "common", "source_roots": ["src/commonMain/kotlin"], "scopes": [] },
                        { "name": "jvmMain", "target_platform": "jvm", "kmp_depends_on": ["commonMain"], "source_roots": ["src/jvmMain/kotlin"], "scopes": [] }
                    ]
                }]
            }))
            .unwrap();
            vlie_sync_core::write_project_config(root, &model).unwrap();
        };
        write_kmp_model(&base_dir);
        write_kmp_model(&sibling_dir);

        let interner = ContentInterner::new();
        let partition = InternerPartition::new(
            TenantId::LOCAL,
            vlie_project_model::repo_group_id(&base_dir),
        );

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        let base_a = report_a.sibling_base.expect("valid kmp base");
        assert_eq!(base_a.file_count(), 2);

        // Give the two primary files valid sparse IDs (simulating prior views
        // and temporary-clone churn).
        let sparse_ids = [FileId::new(15), FileId::new(240)];
        let sparse_base = clone_base_with(&base_a, |_, files| {
            for (file, id) in files.iter_mut().zip(sparse_ids) {
                file.file_id = id;
            }
        });
        assert!(sparse_base.validate_identities().is_ok());

        let mut db_b = VlieDatabase::new();
        let mut vfs_b = Vfs::new();
        let report_b = attach_sibling_workspace(
            &mut db_b,
            &mut vfs_b,
            &sparse_base,
            &sibling_dir,
            &interner,
            partition,
        );
        assert_eq!(report_b.delta_files, Some(0));
        assert_eq!(report_b.interned_hits, 2);
        assert_eq!(report_b.disk_reads, 0);

        let shared_primary = vfs_b
            .lookup(&sibling_dir.join("src/commonMain/kotlin/p/Shared.kt"))
            .unwrap();
        let jvm_primary = vfs_b
            .lookup(&sibling_dir.join("src/jvmMain/kotlin/p/JvmOnly.kt"))
            .unwrap();
        assert_eq!(shared_primary, FileId::new(15));
        assert_eq!(jvm_primary, FileId::new(240));

        // The shared Kotlin file must have a secondary compilation view in
        // `jvmMain` allocated strictly past the reserved sparse namespace.
        let shared_ids = vfs_b.ids_of(shared_primary);
        assert_eq!(
            shared_ids.len(),
            2,
            "expected primary + refining jvmMain view"
        );
        let shared_view = shared_ids[1];
        assert!(shared_view.index() > 240);
        assert_eq!(vfs_b.file_of(shared_view), shared_primary);
        assert_eq!(
            vfs_b.file_path(shared_view),
            vfs_b.file_path(shared_primary)
        );

        let compilations = db_b.file_compilations().expect("compilations");
        let by_file = compilations.by_file(&db_b);
        assert_eq!(by_file[&shared_primary].name.as_str(), "commonMain");
        assert_eq!(by_file[&shared_view].name.as_str(), "jvmMain");
        assert_eq!(by_file[&jvm_primary].name.as_str(), "jvmMain");

        // Primary and view Salsa inputs both exist and share the base's
        // interned `Arc<str>` text and `SharedContent`.
        let base_shared = db_a
            .lookup_file(
                vfs_a
                    .lookup(&base_dir.join("src/commonMain/kotlin/p/Shared.kt"))
                    .unwrap(),
            )
            .unwrap();
        let sf_primary = db_b.lookup_file(shared_primary).unwrap();
        let sf_view = db_b.lookup_file(shared_view).unwrap();
        assert!(Arc::ptr_eq(
            base_shared.content(&db_a),
            sf_primary.content(&db_b)
        ));
        assert!(Arc::ptr_eq(
            base_shared.content(&db_a),
            sf_view.content(&db_b)
        ));
        assert!(sf_primary.shared(&db_b).is_some());
        assert!(sf_view.shared(&db_b).is_some());
        assert_eq!(
            vlie_item_tree::queries::item_tree(&db_b, sf_primary).file,
            shared_primary
        );
        assert_eq!(
            vlie_item_tree::queries::item_tree(&db_b, sf_view).file,
            shared_view
        );
    }

    #[test]
    fn concurrent_sibling_attach_handles_valid_sparse_fast_and_corrupted_snapshots() {
        let tmp = tempfile::tempdir().unwrap();
        let (base_dir, siblings) =
            setup_worktrees(tmp.path(), 6, &["sib-1", "sib-2", "sib-3", "sib-4"]);
        let interner = ContentInterner::new();
        let partition = InternerPartition::new(
            TenantId::LOCAL,
            vlie_project_model::repo_group_id(&base_dir),
        );

        let mut db_a = VlieDatabase::new();
        let mut vfs_a = Vfs::new();
        let report_a =
            bootstrap_workspace_interned(&mut db_a, &mut vfs_a, &base_dir, &interner, partition);
        let base_a = report_a.sibling_base.expect("valid base");

        let sparse_ids = [
            FileId::new(1),
            FileId::new(9),
            FileId::new(25),
            FileId::new(80),
            FileId::new(200),
            FileId::new(512),
        ];
        let valid_sparse = Arc::new(clone_base_with(&base_a, |_, files| {
            for (file, id) in files.iter_mut().zip(sparse_ids) {
                file.file_id = id;
            }
        }));

        // 1. Four concurrent attaches against a valid sparse snapshot on the
        //    fast rebase path (`PreparedBody::Fast`).
        std::thread::scope(|scope| {
            let handles: Vec<_> = siblings
                .iter()
                .map(|dir| {
                    let base = Arc::clone(&valid_sparse);
                    let interner = &interner;
                    scope.spawn(move || {
                        let mut db = VlieDatabase::new();
                        let mut vfs = Vfs::new();
                        let reader = vfs.disk_reader();
                        let prepared = prepare_sibling_attach(
                            dir,
                            &reader,
                            Some(&base),
                            interner,
                            partition,
                            || {},
                        );
                        assert!(matches!(prepared.body, PreparedBody::Fast(_)));
                        let report = apply_prepared_attach(&mut db, &mut vfs, prepared, interner);
                        assert_eq!(report.delta_files, Some(0));
                        assert_eq!(report.interned_hits, 6);
                        assert_eq!(report.disk_reads, 0);
                        assert_eq!(report.bootstrap.files_indexed, sparse_ids);
                        assert!(report.sibling_base.is_some());
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });

        // 2. Four concurrent attaches against a corrupted snapshot recover cleanly.
        let corrupted = Arc::new(clone_base_with(&base_a, |_, files| {
            files[2].file_id = FileId::new(FileId::RESERVED_BIT | 99);
        }));
        std::thread::scope(|scope| {
            let handles: Vec<_> = siblings
                .iter()
                .map(|dir| {
                    let base = Arc::clone(&corrupted);
                    let interner = &interner;
                    scope.spawn(move || {
                        let mut db = VlieDatabase::new();
                        let mut vfs = Vfs::new();
                        let report = attach_sibling_workspace(
                            &mut db, &mut vfs, &base, dir, interner, partition,
                        );
                        assert_eq!(report.delta_files, None);
                        assert_eq!(report.interned_hits, 0);
                        assert_eq!(report.disk_reads, 6);
                        assert_eq!(
                            report.bootstrap.files_indexed,
                            (0..6).map(FileId::new).collect::<Vec<_>>()
                        );
                        assert!(report.sibling_base.is_some());
                    })
                })
                .collect();
            for handle in handles {
                handle.join().unwrap();
            }
        });
    }
}
