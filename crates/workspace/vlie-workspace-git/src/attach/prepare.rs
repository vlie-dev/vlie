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
    /// Whether preparation selected the fast sibling rebase path.
    pub fn is_fast(&self) -> bool {
        matches!(self.body, PreparedBody::Fast(_))
    }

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
