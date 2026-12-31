// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sibling worktree delta attach backed by [`ContentInterner`].
//!
//! When a worktree attaches to a repository group that already has a warm
//! sibling, [`attach_sibling_workspace`] computes the worktree delta
//! ([`worktree_delta_detailed`]), populates the target VFS and Salsa
//! `SourceFile` inputs from the interner for unchanged files without reading
//! them from disk, and reads only files in the delta.

mod fast;
mod snapshot;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use vlie_common::{ContentHash, FileId, Undecodable};
use vlie_salsa::Db;
use vlie_vfs::{DiskReader, SourceEncoding, Vfs};

use self::fast::{FastAttach, FastAttachContext, apply_fast_attach, try_fast_rebase_attach};
use self::snapshot::{
    FileMetaSnapshot, ScanTemplate, SiblingBaseBuild, SiblingFile, build_sibling_base,
    capture_scan_template, copy_keeper_rels, generated_root_rels, scan_target_generated,
    seeded_discovery_scan,
};
use crate::bootstrap::{
    BootstrapReport, WorkspaceScan, apply_workspace_scan_with_interner,
    discover_workspace_for_read, map_language,
};
use crate::delta::{is_build_delta_path, worktree_delta_detailed};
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
}

/// Outcome of bootstrapping or delta-attaching a workspace with an interner.
pub struct AttachReport {
    /// Standard workspace bootstrap report.
    pub bootstrap: BootstrapReport,
    /// Published disk-only snapshot for future siblings in the same group.
    pub sibling_base: Arc<SiblingBase>,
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

enum PreparedBody {
    Scan(Box<WorkspaceScan>),
    Fast(Box<FastAttach>),
}

/// Off-main-loop scan prepared for [`apply_prepared_attach`].
pub struct PreparedAttach {
    /// Target canonical root.
    pub root: PathBuf,
    body: PreparedBody,
    /// Delta size (`added + modified + deleted`) when attached to a warm
    /// sibling, or `None` on a cold scan.
    pub delta_files: Option<usize>,
    /// Files populated from the interner without reading from disk.
    pub interned_hits: usize,
    /// Files read from disk during preparation.
    pub disk_reads: usize,
    partition: InternerPartition,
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
    pub fn read_files(&self) -> Vec<crate::bootstrap::ReadFile> {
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
                    crate::bootstrap::ReadFile {
                        path: vlie_common::logical_path(&target_path),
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
    pub fn uncached_read_files(&self) -> Vec<crate::bootstrap::ReadFile> {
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
                    Some(crate::bootstrap::ReadFile {
                        path: vlie_common::logical_path(&target_path),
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
    if let Some(base) = base {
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
                crate::layout::walked_language(rel).is_some() && !base_rels.contains(rel.as_path())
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
                && let Some((fast, hits, reads)) = try_fast_rebase_attach(
                    base,
                    &canonical_root,
                    reader,
                    &detailed.delta.modified,
                    &detailed.unchanged,
                    interner,
                    partition,
                ) {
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
                    &canonical_root,
                    reader,
                    &seeds,
                    interner,
                    partition,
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

/// Install a [`PreparedAttach`] onto `db` and `vfs` without performing disk I/O.
pub fn apply_prepared_attach<D: Db>(
    db: &mut D,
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
pub fn bootstrap_workspace_interned<D: Db>(
    db: &mut D,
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
pub fn attach_sibling_workspace<D: Db>(
    db: &mut D,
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

/// Inputs for [`refresh_sibling_base`].
pub struct RefreshSiblingBaseArgs<'a> {
    /// Workspace root directory.
    pub root: &'a Path,
    /// Project model fingerprint of the loaded session.
    pub model_fingerprint: u64,
    /// Indexed `FileId`s in workspace order.
    pub files_indexed: &'a [FileId],
    /// Copy keepers recorded on `Workspace`.
    pub copy_keepers: &'a BTreeSet<FileId>,
    /// Root-relative generated-source directories declared by the project model.
    pub generated_roots_rel: Vec<PathBuf>,
    /// Daemon-wide content interner.
    pub interner: &'a ContentInterner,
    /// Partition key for this worktree.
    pub partition: InternerPartition,
}

/// Refresh a session's [`SiblingBase`] and [`SessionRetention`] after an
/// incremental disk update or reconciliation, ensuring any newly modified or
/// created file is interned and editor overlays never leak into [`SiblingBase`].
pub fn refresh_sibling_base<D: Db>(
    db: &mut D,
    vfs: &Vfs,
    args: RefreshSiblingBaseArgs<'_>,
) -> (Arc<SiblingBase>, SessionRetention) {
    let RefreshSiblingBaseArgs {
        root,
        model_fingerprint,
        files_indexed,
        copy_keepers,
        mut generated_roots_rel,
        interner,
        partition,
    } = args;
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let reader = vfs.disk_reader();
    let mut retention = SessionRetention::new(partition);
    let mut relative_paths = Vec::with_capacity(files_indexed.len());
    let mut files = Vec::with_capacity(files_indexed.len());
    let mut hashes = FxHashSet::default();
    let mut seen_primaries = FxHashSet::default();

    for &id in files_indexed {
        let primary = vfs.file_of(id);
        if !seen_primaries.insert(primary) {
            continue;
        }
        let path = vfs.file_path(primary);
        let Ok(relative) = path.strip_prefix(&canonical_root) else {
            continue;
        };
        let Some(content) = vfs.disk_content(primary) else {
            continue;
        };
        let hash = vfs.content_hash(primary);
        if hash.is_unknown() {
            continue;
        }
        let file_lang = vfs.language(primary);
        let lang = map_language(file_lang);
        let entry = interner.intern(partition, hash, lang, content);
        retention.retain(Arc::clone(&entry));

        // Attach shared content on the Salsa input when no editor overlay is active.
        if !vfs.has_overlay(primary) {
            for view_id in vfs.ids_of(primary) {
                if let Some(sf) = db.lookup_file(view_id)
                    && sf.content_hash(db) == hash
                    && sf.language(db) == lang
                    && sf.shared(db).is_none()
                {
                    let durability = db
                        .file_durability(view_id)
                        .unwrap_or(salsa::Durability::MEDIUM);
                    sf.set_shared(db)
                        .with_durability(durability)
                        .to(Some(entry.shared_content()));
                }
            }
        }

        hashes.insert(hash);
        relative_paths.push(relative.to_path_buf());
        files.push(SiblingFile {
            file_id: primary,
            language: file_lang,
            encoding: reader.encoding_for(path),
            hash,
            undecodable: vfs.disk_undecodable(primary),
            disk_mtime: vfs.disk_mtime(primary),
            interned: entry,
            version: None,
            module: None,
            compilation: None,
            classpath_incomplete: false,
            trusted: false,
        });
    }

    let copy_keepers_rel = copy_keepers
        .iter()
        .filter_map(|&id| {
            vfs.file_path(vfs.file_of(id))
                .strip_prefix(&canonical_root)
                .ok()
                .map(Path::to_path_buf)
        })
        .collect();
    if generated_roots_rel.is_empty() {
        generated_roots_rel = vlie_common::GENERATED_SOURCE_DIRS
            .iter()
            .map(PathBuf::from)
            .collect();
    }

    let base = Arc::new(SiblingBase {
        root: canonical_root,
        model_fingerprint,
        relative_paths: Arc::from(relative_paths),
        files,
        hashes,
        copy_keepers_rel,
        generated_roots_rel,
        scan_template: None,
    });
    (base, retention)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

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
            &report_a.sibling_base,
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
            &report_a.sibling_base,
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
            &report_a.sibling_base,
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
            &report_a.sibling_base,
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
            &report_a.sibling_base,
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
            Some(&report_a.sibling_base),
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
            &report_a.sibling_base,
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
            Some(&report_a.sibling_base),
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
