// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot building, scan-template capture, and general seeded discovery for
//! sibling worktree attach.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{
    ContentHash, FileId, SnapshotIdentityNamespace, TargetVersions, Undecodable,
};
use vlie_vfs::{DiskRead, DiskReader, FileLanguage, SourceEncoding, Vfs};

use super::{FileSeed, SiblingBase};
use crate::bootstrap::{
    ModuleRoots, SeededScanEntry, SourceLayout, WorkspaceScan, discover_workspace_with_seeds,
    map_language, walk_source_files,
};
use crate::interner::{ContentInterner, InternedFile, InternerPartition};

/// One indexed disk file recorded on a warm [`SiblingBase`].
///
/// Its relative path lives at the matching index in `SiblingBase::relative_paths`
/// so sibling attaches with an identical file set share the entire path table
/// via `Arc::clone`.
pub(super) struct SiblingFile {
    pub(super) file_id: FileId,
    pub(super) language: FileLanguage,
    pub(super) encoding: SourceEncoding,
    pub(super) hash: ContentHash,
    pub(super) undecodable: Option<Arc<Undecodable>>,
    pub(super) disk_mtime: Option<SystemTime>,
    pub(super) interned: Arc<InternedFile>,
    pub(super) version: Option<TargetVersions>,
    pub(super) module: Option<smol_str::SmolStr>,
    pub(super) compilation: Option<vlie_salsa::CompilationId>,
    pub(super) classpath_incomplete: bool,
    pub(super) trusted: bool,
}

/// Compact root-level scan metadata (zero per-file path copies) captured from a
/// simple workspace scan so a sibling with identical build model and no added
/// or deleted files skips full discovery.
pub(super) struct ScanTemplate {
    pub(super) source_root_rels: Vec<PathBuf>,
    pub(super) encoding_rels: Vec<(PathBuf, SourceEncoding)>,
    pub(super) default_versions: TargetVersions,
    pub(super) module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    pub(super) synced: bool,
    pub(super) layout_header: SourceLayout,
}

pub(super) struct FileMetaSnapshot {
    path_versions: BTreeMap<PathBuf, TargetVersions>,
    path_modules: BTreeMap<PathBuf, smol_str::SmolStr>,
    path_compilations: BTreeMap<PathBuf, vlie_salsa::CompilationId>,
    classpath_incomplete: FxHashSet<PathBuf>,
    trusted: FxHashSet<PathBuf>,
}

impl FileMetaSnapshot {
    pub(super) fn from_scan(scan: &WorkspaceScan) -> Self {
        Self {
            path_versions: scan.path_versions.clone(),
            path_modules: scan.path_modules.clone(),
            path_compilations: scan.path_compilations.clone(),
            classpath_incomplete: scan.classpath_incomplete.clone(),
            trusted: scan.trusted.clone(),
        }
    }
}

pub(super) struct SiblingBaseBuild<'a> {
    pub(super) root: PathBuf,
    pub(super) model_fingerprint: u64,
    pub(super) vfs: &'a Vfs,
    pub(super) files_indexed: &'a [FileId],
    pub(super) interned_by_id: &'a FxHashMap<FileId, Arc<InternedFile>>,
    pub(super) meta: &'a FileMetaSnapshot,
    pub(super) copy_keepers_rel: FxHashSet<PathBuf>,
    pub(super) generated_roots_rel: Vec<PathBuf>,
    pub(super) scan_template: Option<ScanTemplate>,
}

/// General delta-attach path: discovers the target workspace's file structure
/// while reusing interned text and metadata for every unchanged file so disk
/// reads happen only for files in the delta (or whose encoding changed).
pub(super) fn seeded_discovery_scan(
    target_root: &Path,
    reader: &DiskReader,
    seeds: &FxHashMap<PathBuf, FileSeed>,
    interner: &ContentInterner,
    partition: InternerPartition,
    on_total: impl FnOnce(usize),
    mut on_file: impl FnMut(),
) -> (WorkspaceScan, usize, usize) {
    let discovered = discover_workspace_with_seeds(target_root, reader, seeds);
    let crate::bootstrap::DiscoveredWorkspace { mut scan, files } = discovered;
    let mut target_reader = reader.clone();
    target_reader.set_source_encodings(scan.encodings.iter().cloned());

    let mut interned_hits = 0usize;
    let mut disk_reads = 0usize;
    on_total(files.len());
    scan.discovered = Vec::with_capacity(files.len());
    scan.seeded = FxHashMap::with_capacity_and_hasher(files.len(), Default::default());

    for (path, language) in files {
        let lang = map_language(language);
        if let Some(seed) = seeds.get(&path)
            && seed.interned.key().language == lang
            && seed.encoding == target_reader.encoding_for(&path)
        {
            let read = DiskRead::Loaded {
                content: seed.interned.content(),
                hash: seed.hash,
                mtime: seed.target_mtime,
                undecodable: seed.undecodable.clone(),
            };
            scan.seeded.insert(
                path.clone(),
                SeededScanEntry {
                    preferred_id: Some(seed.file_id),
                    interned: Arc::clone(&seed.interned),
                    known_canonical: seed.known_canonical,
                },
            );
            scan.discovered.push((path, language, Ok(read)));
            interned_hits += 1;
            on_file();
            continue;
        }
        disk_reads += 1;
        let read = target_reader.read(&path);
        let read = match read {
            Ok(DiskRead::Loaded {
                content,
                hash,
                mtime,
                undecodable,
            }) => {
                let entry = interner.intern(partition, hash, lang, content);
                let shared_text = entry.content();
                scan.seeded.insert(
                    path.clone(),
                    SeededScanEntry {
                        preferred_id: None,
                        interned: entry,
                        known_canonical: false,
                    },
                );
                Ok(DiskRead::Loaded {
                    content: shared_text,
                    hash,
                    mtime,
                    undecodable,
                })
            }
            other => other,
        };
        scan.discovered.push((path, language, read));
        on_file();
    }

    (scan, interned_hits, disk_reads)
}

pub(super) fn capture_scan_template(root: &Path, scan: &WorkspaceScan) -> Option<ScanTemplate> {
    if !scan.views.is_empty()
        || !scan.path_placements.is_empty()
        || !scan.source_path_roots.is_empty()
        || !scan.source_path_files.is_empty()
        || scan.captured.is_some()
        || scan.layout.unread_paths().next().is_some()
        || scan.discovered.iter().any(|(_, _, read)| read.is_err())
        || scan.layout.candidate_count() != scan.discovered.len()
    {
        return None;
    }
    let source_root_rels = relativize_paths(root, &scan.source_roots)?;
    let encoding_rels = relativize_encodings(root, &scan.encodings)?;
    Some(ScanTemplate {
        source_root_rels,
        encoding_rels,
        default_versions: scan.default_versions,
        module_dependencies: scan.module_dependencies.clone(),
        synced: scan.synced,
        layout_header: scan.layout.clone_header(),
    })
}

pub(super) fn extract_root_tables(
    resolved: &crate::bootstrap::ResolvedModules,
) -> (Vec<PathBuf>, Vec<(PathBuf, SourceEncoding)>, Vec<PathBuf>) {
    let mut walked = FxHashSet::default();
    let source_roots: Vec<PathBuf> = resolved
        .modules
        .iter()
        .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
        .filter(|path| walked.insert(path.clone()))
        .collect();
    let mut encoded = FxHashSet::default();
    let encodings: Vec<(PathBuf, SourceEncoding)> = resolved
        .modules
        .iter()
        .flat_map(|m| {
            let encoding =
                SourceEncoding::javac(m.javac.as_ref().and_then(|javac| javac.encoding.as_deref()));
            m.roots
                .iter()
                .map(|r| r.path.clone())
                .chain(m.source_path_entries().into_iter().cloned())
                .map(move |path| (path, encoding.clone()))
        })
        .filter(|(path, _)| encoded.insert(path.clone()))
        .collect();
    let trusted_roots = resolved
        .modules
        .iter()
        .take(resolved.synced_root_count)
        .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
        .chain(
            resolved
                .modules
                .iter()
                .flat_map(|m| m.source_path_entries().into_iter().cloned()),
        )
        .collect();
    (source_roots, encodings, trusted_roots)
}

pub(super) fn build_sibling_base(args: SiblingBaseBuild<'_>) -> Arc<SiblingBase> {
    let SiblingBaseBuild {
        root,
        model_fingerprint,
        vfs,
        files_indexed,
        interned_by_id,
        meta,
        copy_keepers_rel,
        generated_roots_rel,
        scan_template,
    } = args;
    let reader = vfs.disk_reader();
    let mut relative_paths = Vec::with_capacity(files_indexed.len());
    let mut files = Vec::with_capacity(files_indexed.len());
    let mut hashes = FxHashSet::default();
    let mut seen_primaries = FxHashSet::default();
    for &id in files_indexed {
        let primary = vfs.file_of(id);
        if !seen_primaries.insert(primary) {
            continue;
        }
        let Some(interned) = interned_by_id.get(&primary) else {
            continue;
        };
        let path = vfs.file_path(primary);
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        let hash = vfs.content_hash(primary);
        if hash.is_unknown() {
            continue;
        }
        hashes.insert(hash);
        relative_paths.push(relative.to_path_buf());
        files.push(SiblingFile {
            file_id: primary,
            language: vfs.language(primary),
            encoding: reader.encoding_for(path),
            hash,
            undecodable: vfs.disk_undecodable(primary),
            disk_mtime: vfs.disk_mtime(primary),
            interned: Arc::clone(interned),
            version: meta.path_versions.get(path).copied(),
            module: meta.path_modules.get(path).cloned(),
            compilation: meta.path_compilations.get(path).cloned(),
            classpath_incomplete: meta.classpath_incomplete.contains(path),
            trusted: meta.trusted.contains(path),
        });
    }
    normalize_snapshot_file_ids(&mut files);
    Arc::new(SiblingBase {
        root,
        model_fingerprint,
        relative_paths: Arc::from(relative_paths),
        files,
        hashes,
        copy_keepers_rel,
        generated_roots_rel,
        scan_template,
    })
}

/// Ensure a published snapshot's exported preferred IDs satisfy
/// [`SnapshotIdentityNamespace`]. Live session IDs are preserved verbatim when
/// they fit; if heavy deletions leave surviving live IDs outside the snapshot
/// bound, compact the exported IDs to `0..files.len()` without altering the
/// live VFS.
pub(super) fn normalize_snapshot_file_ids(files: &mut [SiblingFile]) {
    if SnapshotIdentityNamespace::validate(
        files.len(),
        files.iter().map(|file| file.file_id),
    )
    .is_ok()
    {
        return;
    }
    for (idx, file) in files.iter_mut().enumerate() {
        let Ok(raw) = u32::try_from(idx) else {
            break;
        };
        file.file_id = FileId::new(raw);
    }
}

pub(super) fn generated_root_rels(root: &Path, modules: &[ModuleRoots]) -> Vec<PathBuf> {
    let mut rels: BTreeSet<PathBuf> = BTreeSet::new();
    for m in modules {
        for r in &m.roots {
            if r.generated
                && let Ok(rel) = r.path.strip_prefix(root)
            {
                rels.insert(rel.to_path_buf());
            }
        }
    }
    for default in vlie_common::GENERATED_SOURCE_DIRS {
        rels.insert(PathBuf::from(default));
    }
    rels.into_iter().collect()
}

pub(super) fn scan_target_generated(
    target_root: &Path,
    generated_roots_rel: &[PathBuf],
    base_rels: &FxHashSet<&Path>,
) -> Vec<PathBuf> {
    let mut added = Vec::new();
    let mut unread = Vec::new();
    for rel_dir in generated_roots_rel {
        let dir = vlie_common::join_path(target_root, rel_dir);
        if !dir.is_dir() {
            continue;
        }
        let canonical_dir = dir.canonicalize().unwrap_or(dir);
        for (path, _) in walk_source_files(&canonical_dir, &mut unread) {
            if let Ok(rel) = path.strip_prefix(target_root)
                && !base_rels.contains(rel)
            {
                added.push(rel.to_path_buf());
            }
        }
    }
    added
}

pub(super) fn copy_keeper_rels(root: &Path, keepers: &FxHashSet<PathBuf>) -> FxHashSet<PathBuf> {
    keepers
        .iter()
        .filter_map(|path| path.strip_prefix(root).ok().map(Path::to_path_buf))
        .collect()
}

pub(super) fn relativize_paths(root: &Path, paths: &[PathBuf]) -> Option<Vec<PathBuf>> {
    paths
        .iter()
        .map(|path| {
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            canonical.strip_prefix(root).ok().map(Path::to_path_buf)
        })
        .collect()
}

pub(super) fn relativize_encodings(
    root: &Path,
    encodings: &[(PathBuf, SourceEncoding)],
) -> Option<Vec<(PathBuf, SourceEncoding)>> {
    encodings
        .iter()
        .map(|(path, encoding)| {
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            let rel = canonical.strip_prefix(root).ok()?.to_path_buf();
            Some((rel, encoding.clone()))
        })
        .collect()
}
