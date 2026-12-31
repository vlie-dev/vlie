// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot building, scan-template capture, and general seeded discovery for
//! sibling worktree attach.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use vlie_common::{
    ContentHash, FileId, SnapshotIdentityError, SnapshotIdentityNamespace, TargetVersions,
    Undecodable,
};
use vlie_salsa::Db;
use vlie_vfs::{DiskRead, DiskReader, FileLanguage, SourceEncoding, Vfs};

use super::{FileSeed, SiblingBase};
use crate::bootstrap::{
    ModuleRoots, SeededScanEntry, SourceLayout, WorkspaceScan, discover_workspace_with_seeds,
    map_language, walk_source_files,
};
use crate::interner::{ContentInterner, InternedFile, InternerPartition, SessionRetention};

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
#[derive(Clone)]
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

pub(super) struct SeededDiscoveryArgs<'a> {
    pub(super) target_root: &'a Path,
    pub(super) reader: &'a DiskReader,
    pub(super) seeds: &'a FxHashMap<PathBuf, FileSeed>,
    pub(super) base_namespace: SnapshotIdentityNamespace,
    pub(super) interner: &'a ContentInterner,
    pub(super) partition: InternerPartition,
}

/// General delta-attach path: discovers the target workspace's file structure
/// while reusing interned text and metadata for every unchanged file so disk
/// reads happen only for files in the delta (or whose encoding changed).
pub(super) fn seeded_discovery_scan(
    args: &SeededDiscoveryArgs<'_>,
    on_total: impl FnOnce(usize),
    mut on_file: impl FnMut(),
) -> (WorkspaceScan, usize, usize) {
    let &SeededDiscoveryArgs {
        target_root,
        reader,
        seeds,
        base_namespace,
        interner,
        partition,
    } = args;
    let discovered = discover_workspace_with_seeds(target_root, reader, seeds);
    let crate::bootstrap::DiscoveredWorkspace { mut scan, files } = discovered;
    let mut target_reader = reader.clone();
    target_reader.set_source_encodings(scan.encodings.iter().cloned());

    let mut interned_hits = 0usize;
    let mut disk_reads = 0usize;
    on_total(files.len());
    scan.discovered = Vec::with_capacity(files.len());
    scan.seeded = FxHashMap::with_capacity_and_hasher(files.len(), Default::default());
    scan.seeded_namespace = Some(base_namespace);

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

pub(super) fn build_sibling_base(args: SiblingBaseBuild<'_>) -> Option<Arc<SiblingBase>> {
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
    publish_sibling_base(SiblingBase {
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

/// Normalize exported preferred IDs and publish `base` only if it passes
/// full snapshot validation (file count, path alignment, path uniqueness, and
/// [`SnapshotIdentityNamespace`]).
pub(super) fn publish_sibling_base(base: SiblingBase) -> Option<Arc<SiblingBase>> {
    publish_sibling_base_with_max(base, SnapshotIdentityNamespace::MAX_FILE_COUNT)
}

fn publish_sibling_base_with_max(
    mut base: SiblingBase,
    max_file_count: usize,
) -> Option<Arc<SiblingBase>> {
    if let Err(error) = normalize_snapshot_file_ids_with_max(&mut base.files, max_file_count) {
        tracing::warn!(
            root = %base.root.display(),
            %error,
            "omitted unpublishable sibling snapshot"
        );
        return None;
    }
    if let Err(error) = base.validate_snapshot() {
        tracing::warn!(
            root = %base.root.display(),
            %error,
            "omitted invalid sibling snapshot"
        );
        return None;
    }
    Some(Arc::new(base))
}

/// Ensure exported snapshot preferred IDs satisfy [`SnapshotIdentityNamespace`]
/// within `max_file_count`. Live session IDs are preserved verbatim when they
/// fit; if heavy deletions or multi-root collisions push live IDs past the
/// density bound while `files.len() <= max_file_count`, compact exported IDs
/// to `0..files.len()` without mutating the live VFS and re-validate.
fn normalize_snapshot_file_ids_with_max(
    files: &mut [SiblingFile],
    max_file_count: usize,
) -> Result<SnapshotIdentityNamespace, SnapshotIdentityError> {
    if files.len() > max_file_count {
        return Err(SnapshotIdentityError::FileCountOutOfRange {
            file_count: files.len(),
            max: max_file_count,
        });
    }
    if let Ok(ns) =
        SnapshotIdentityNamespace::validate(files.len(), files.iter().map(|file| file.file_id))
    {
        return Ok(ns);
    }
    for (idx, file) in files.iter_mut().enumerate() {
        let Ok(raw) = u32::try_from(idx) else {
            return Err(SnapshotIdentityError::FileCountOutOfRange {
                file_count: files.len(),
                max: max_file_count,
            });
        };
        file.file_id = FileId::new(raw);
    }
    SnapshotIdentityNamespace::validate(files.len(), files.iter().map(|file| file.file_id))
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
/// Returns `None` for the snapshot if the workspace cannot be represented
/// within [`SnapshotIdentityNamespace`].
pub fn refresh_sibling_base<D: Db>(
    db: &mut D,
    vfs: &Vfs,
    args: RefreshSiblingBaseArgs<'_>,
) -> (Option<Arc<SiblingBase>>, SessionRetention) {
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

    let base = publish_sibling_base(SiblingBase {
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

#[cfg(test)]
mod tests {
    use std::fs;

    use vlie_salsa::VlieDatabase;

    use super::*;
    use crate::interner::TenantId;

    #[test]
    fn publish_rejects_unrepresentable_file_count_and_compacts_build_and_refresh() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let survivor_path = root.join("Survivor.java");
        fs::write(&survivor_path, "class Survivor {}\n").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let many_ids: Vec<FileId> = (0..2001).map(FileId::new).collect();
        let ns = SnapshotIdentityNamespace::validate(2001, many_ids).unwrap();
        vfs.reserve_snapshot_namespace(&ns);
        let live_id =
            vfs.intern_file_with_id(&survivor_path, FileLanguage::Java, Some(FileId::new(2000)));
        assert_eq!(live_id, FileId::new(2000));
        vfs.load_file(live_id).unwrap();

        let interner = ContentInterner::new();
        let partition = InternerPartition::new(TenantId::LOCAL, vlie_project::repo_group_id(&root));
        let entry = interner.intern(
            partition,
            vfs.content_hash(live_id),
            vlie_common::Language::Java,
            vfs.disk_content(live_id).unwrap(),
        );
        let mut interned_by_id = FxHashMap::default();
        interned_by_id.insert(live_id, Arc::clone(&entry));

        // 1. `build_sibling_base` compacts extreme sparse survivors without
        //    mutating the live VFS.
        let meta = FileMetaSnapshot {
            path_versions: BTreeMap::new(),
            path_modules: BTreeMap::new(),
            path_compilations: BTreeMap::new(),
            classpath_incomplete: FxHashSet::default(),
            trusted: FxHashSet::default(),
        };
        let built = build_sibling_base(SiblingBaseBuild {
            root: root.clone(),
            model_fingerprint: 0,
            vfs: &vfs,
            files_indexed: &[live_id],
            interned_by_id: &interned_by_id,
            meta: &meta,
            copy_keepers_rel: FxHashSet::default(),
            generated_roots_rel: Vec::new(),
            scan_template: None,
        })
        .expect("compacted build snapshot must publish");
        assert_eq!(vfs.lookup(&survivor_path), Some(FileId::new(2000)));
        assert!(built.validate_identities().is_ok());
        assert_eq!(built.files[0].file_id, FileId::new(0));

        // 2. `refresh_sibling_base` compacts the same sparse survivor without
        //    mutating the live VFS.
        let (refreshed, _retention) = refresh_sibling_base(
            &mut db,
            &vfs,
            RefreshSiblingBaseArgs {
                root: &root,
                model_fingerprint: 0,
                files_indexed: &[live_id],
                copy_keepers: &BTreeSet::new(),
                generated_roots_rel: Vec::new(),
                interner: &interner,
                partition,
            },
        );
        let refreshed = refreshed.expect("compacted refresh snapshot must publish");
        assert_eq!(vfs.lookup(&survivor_path), Some(FileId::new(2000)));
        assert!(refreshed.validate_identities().is_ok());
        assert_eq!(refreshed.files[0].file_id, FileId::new(0));

        // 3. Unrepresentable count (`files.len() > max_file_count`) is
        //    explicitly rejected and omitted instead of publishing an invalid
        //    snapshot.
        let mut oversized_files = Vec::new();
        let mut oversized_paths = Vec::new();
        for idx in 0..3 {
            oversized_paths.push(PathBuf::from(format!("F{idx}.java")));
            oversized_files.push(SiblingFile {
                file_id: FileId::new(idx as u32),
                language: FileLanguage::Java,
                encoding: SourceEncoding::default(),
                hash: vfs.content_hash(live_id),
                undecodable: None,
                disk_mtime: None,
                interned: Arc::clone(&entry),
                version: None,
                module: None,
                compilation: None,
                classpath_incomplete: false,
                trusted: false,
            });
        }
        assert_eq!(
            normalize_snapshot_file_ids_with_max(&mut oversized_files, 2),
            Err(SnapshotIdentityError::FileCountOutOfRange {
                file_count: 3,
                max: 2,
            })
        );
        let unpublishable = SiblingBase {
            root,
            model_fingerprint: 0,
            relative_paths: Arc::from(oversized_paths),
            files: oversized_files,
            hashes: FxHashSet::default(),
            copy_keepers_rel: FxHashSet::default(),
            generated_roots_rel: Vec::new(),
            scan_template: None,
        };
        assert!(publish_sibling_base_with_max(unpublishable, 2).is_none());
    }
}
