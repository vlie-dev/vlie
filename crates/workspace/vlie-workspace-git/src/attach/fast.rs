// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fast-path sibling attach when the target shares the base worktree's build
//! model, source roots, and exact file set with only modified files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{ContentHash, FileId, SnapshotIdentityNamespace, TargetVersions, Undecodable};
use vlie_salsa::{Db, VlieDatabase};
use vlie_vfs::{DiskRead, DiskReader, FileLanguage, SourceEncoding, Vfs};

use super::snapshot::{
    ScanTemplate, SiblingFile, publish_sibling_base, relativize_encodings, relativize_paths,
};
use super::{AttachReport, SiblingBase};
use crate::delta::UnchangedFileStats;
use vlie_workspace::bootstrap::{
    BootstrapReport, ModuleRoots, SourceLayout, WorkspaceInputs, install_workspace_inputs,
    intern_into_db_with_shared, map_language, resolve_modules,
};
use vlie_workspace::interner::{
    ContentInterner, InternedFile, InternerPartition, SessionRetention,
};
use vlie_workspace::working_set::{RootModules, WorkingSet};

pub(super) struct FastAttachFile {
    pub(super) file_id: FileId,
    pub(super) language: FileLanguage,
    pub(super) encoding: SourceEncoding,
    pub(super) content: Arc<str>,
    pub(super) hash: ContentHash,
    pub(super) mtime: Option<SystemTime>,
    pub(super) undecodable: Option<Arc<Undecodable>>,
    pub(super) interned: Arc<InternedFile>,
    pub(super) known_canonical: bool,
    pub(super) version: Option<TargetVersions>,
    pub(super) module: Option<smol_str::SmolStr>,
    pub(super) compilation: Option<vlie_salsa::CompilationId>,
    pub(super) classpath_incomplete: bool,
    pub(super) trusted: bool,
}

pub(super) struct FastAttach {
    pub(super) namespace: SnapshotIdentityNamespace,
    pub(super) model_fingerprint: u64,
    pub(super) workspace_descriptor: Option<PathBuf>,
    pub(super) modules: Vec<ModuleRoots>,
    pub(super) source_roots: Vec<PathBuf>,
    pub(super) encodings: Vec<(PathBuf, SourceEncoding)>,
    pub(super) trusted_roots: Vec<PathBuf>,
    pub(super) default_versions: TargetVersions,
    pub(super) module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    pub(super) synced: bool,
    pub(super) model_warning: Option<String>,
    pub(super) working_set: WorkingSet,
    pub(super) base_root: PathBuf,
    pub(super) layout_header: SourceLayout,
    pub(super) source_root_rels: Vec<PathBuf>,
    pub(super) encoding_rels: Vec<(PathBuf, SourceEncoding)>,
    pub(super) generated_roots_rel: Vec<PathBuf>,
    pub(super) copy_keepers_rel: FxHashSet<PathBuf>,
    pub(super) relative_paths: Arc<[PathBuf]>,
    pub(super) files: Vec<FastAttachFile>,
}

pub(super) struct FastAttachContext {
    pub(super) workspace_root: PathBuf,
    pub(super) delta_files: Option<usize>,
    pub(super) interned_hits: usize,
    pub(super) disk_reads: usize,
    pub(super) partition: InternerPartition,
}

pub(super) struct FastRebaseArgs<'a> {
    pub(super) base: &'a SiblingBase,
    pub(super) namespace: SnapshotIdentityNamespace,
    pub(super) target_root: &'a Path,
    pub(super) reader: &'a DiskReader,
    pub(super) modified_rels: &'a [PathBuf],
    pub(super) unchanged: &'a FxHashMap<PathBuf, UnchangedFileStats>,
    pub(super) interner: &'a ContentInterner,
    pub(super) partition: InternerPartition,
}

/// Fast path when the target has the exact same build model, source roots, and
/// file set as `base` with only modified files: avoids full seeded discovery
/// and intermediate path-keyed maps while verifying that no unlisted source
/// file (such as a Git-ignored source present only in the target) exists.
pub(super) fn try_fast_rebase_attach(
    args: &FastRebaseArgs<'_>,
) -> Option<(FastAttach, usize, usize)> {
    let &FastRebaseArgs {
        base,
        namespace,
        target_root,
        reader,
        modified_rels,
        unchanged,
        interner,
        partition,
    } = args;
    let template = base.scan_template.as_ref()?;
    if !base.copy_keepers_rel.is_empty()
        || vlie_sync_core::capture::load_captured(target_root).is_some()
    {
        return None;
    }
    let resolved = resolve_modules(target_root);
    if resolved.model_fingerprint != base.model_fingerprint || resolved.synced != template.synced {
        return None;
    }
    let (source_roots, encodings, trusted_roots) = resolved.root_tables();
    let target_source_root_rels = relativize_paths(target_root, &source_roots)?;
    let target_encoding_rels = relativize_encodings(target_root, &encodings)?;
    if target_source_root_rels != template.source_root_rels
        || target_encoding_rels != template.encoding_rels
    {
        return None;
    }

    let mut target_reader = reader.clone();
    target_reader.set_source_encodings(encodings.iter().cloned());

    let modified_set: FxHashSet<&Path> = modified_rels.iter().map(PathBuf::as_path).collect();
    type LoadedModified = (
        Arc<str>,
        ContentHash,
        Option<SystemTime>,
        Option<Arc<Undecodable>>,
        Arc<InternedFile>,
    );
    let mut modified_reads: FxHashMap<usize, LoadedModified> = FxHashMap::default();
    let mut seen_modified_hashes: FxHashSet<ContentHash> = FxHashSet::default();
    let mut disk_reads = 0usize;

    for (idx, file) in base.files.iter().enumerate() {
        let rel = base.relative_paths[idx].as_path();
        if !modified_set.contains(rel) {
            continue;
        }
        let target_path = target_root.join(rel);
        let read = target_reader.read(&target_path).ok()?;
        disk_reads += 1;
        let DiskRead::Loaded {
            content,
            hash,
            mtime,
            undecodable,
        } = read
        else {
            // File grew past size limit — fall back to full discovery.
            return None;
        };
        if base.hashes.contains(&hash) || !seen_modified_hashes.insert(hash) {
            // Modified content matches another file's hash (either in `base`
            // or another modified file in `target`) — fall back so copy
            // deduplication runs with full context.
            return None;
        }
        let entry = interner.intern(partition, hash, map_language(file.language), content);
        let shared_content = entry.content();
        modified_reads.insert(idx, (shared_content, hash, mtime, undecodable, entry));
    }

    let mut files = Vec::with_capacity(base.files.len());
    let mut interned_hits = 0usize;

    for (idx, file) in base.files.iter().enumerate() {
        let (content, hash, mtime, undecodable, interned, known_canonical) =
            if let Some((content, hash, mtime, undecodable, entry)) = modified_reads.remove(&idx) {
                (content, hash, mtime, undecodable, entry, false)
            } else {
                let stats = unchanged.get(base.relative_paths[idx].as_path())?;
                if stats.base_mtime.is_none()
                    || stats.base_mtime != file.disk_mtime
                    || stats.target_symlink
                {
                    return None;
                }
                interned_hits += 1;
                (
                    file.interned.content(),
                    file.hash,
                    stats.target_mtime,
                    file.undecodable.clone(),
                    Arc::clone(&file.interned),
                    true,
                )
            };
        files.push(FastAttachFile {
            file_id: file.file_id,
            language: file.language,
            encoding: file.encoding.clone(),
            content,
            hash,
            mtime,
            undecodable,
            interned,
            known_canonical,
            version: file.version,
            module: file.module.clone(),
            compilation: file.compilation.clone(),
            classpath_incomplete: file.classpath_incomplete,
            trusted: file.trusted,
        });
    }

    Some((
        FastAttach {
            namespace,
            model_fingerprint: resolved.model_fingerprint,
            workspace_descriptor: resolved.workspace_descriptor,
            modules: resolved.modules,
            source_roots,
            encodings,
            trusted_roots,
            default_versions: template.default_versions,
            module_dependencies: template.module_dependencies.clone(),
            synced: template.synced,
            model_warning: resolved.model_warning,
            working_set: resolved.working_set,
            base_root: base.root.clone(),
            layout_header: template.layout_header.clone(),
            source_root_rels: target_source_root_rels,
            encoding_rels: target_encoding_rels,
            generated_roots_rel: base.generated_roots_rel.clone(),
            copy_keepers_rel: base.copy_keepers_rel.clone(),
            relative_paths: Arc::clone(&base.relative_paths),
            files,
        },
        interned_hits,
        disk_reads,
    ))
}

pub(super) fn apply_fast_attach(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    fast: FastAttach,
    context: FastAttachContext,
) -> AttachReport {
    let FastAttachContext {
        workspace_root,
        delta_files,
        interned_hits,
        disk_reads,
        partition,
    } = context;
    let FastAttach {
        namespace,
        model_fingerprint,
        workspace_descriptor,
        modules,
        source_roots,
        encodings,
        trusted_roots,
        default_versions,
        module_dependencies,
        synced,
        model_warning,
        working_set,
        base_root,
        layout_header,
        source_root_rels,
        encoding_rels,
        generated_roots_rel,
        copy_keepers_rel,
        relative_paths,
        files,
    } = fast;

    vfs.set_source_encodings(encodings);
    vfs.set_trusted_roots(trusted_roots);
    vfs.reserve(files.len());
    vfs.reserve_snapshot_namespace(&namespace);

    let mut file_ids = Vec::with_capacity(files.len());
    let mut uncached_files = Vec::new();
    let mut sibling_files = Vec::with_capacity(files.len());
    let mut hashes = FxHashSet::with_capacity_and_hasher(files.len(), Default::default());
    let mut retention = SessionRetention::new(partition);
    let mut candidates = BTreeMap::new();
    let mut overrides: BTreeMap<FileId, TargetVersions> = db
        .language_versions()
        .map(|lv| lv.overrides(db).clone())
        .unwrap_or_default();
    let mut assignments: BTreeMap<FileId, smol_str::SmolStr> = db
        .module_assignments()
        .map(|ma| ma.by_file(db).clone())
        .unwrap_or_default();
    let mut root_modules: FxHashMap<FileId, Option<smol_str::SmolStr>> =
        FxHashMap::with_capacity_and_hasher(files.len(), Default::default());
    let mut by_file: BTreeMap<FileId, vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    let mut incomplete: BTreeSet<FileId> = db
        .classpath_completeness()
        .map(|cc| cc.incomplete(db).clone())
        .unwrap_or_default();
    let mut unbuilt: BTreeSet<FileId> = db
        .default_build()
        .map(|build| build.unbuilt(db).clone())
        .unwrap_or_default();
    let keepers: BTreeSet<FileId> = db
        .workspace()
        .map(|w| w.copy_keepers(db).clone())
        .unwrap_or_default();
    let placements = db
        .module_placements()
        .map(|p| p.by_file(db).clone())
        .unwrap_or_default();
    let on_source_path = db
        .source_paths()
        .map(|p| p.files(db).clone())
        .unwrap_or_default();

    for (idx, file) in files.into_iter().enumerate() {
        vlie_runtime::cancellation::checkpoint();
        let hash = file.hash;
        let mtime = file.mtime;
        let undecodable_clone = file.undecodable.clone();
        let read = DiskRead::Loaded {
            content: file.content,
            hash,
            mtime,
            undecodable: file.undecodable,
        };
        let target_path = workspace_root.join(&relative_paths[idx]);
        let file_id = if file.known_canonical {
            vfs.intern_known_canonical(target_path, file.language, Some(file.file_id))
        } else {
            vfs.intern_file_with_id(&target_path, file.language, Some(file.file_id))
        };
        vfs.install(file_id, read);
        if !file.interned.has_item_tree(vfs.file_path(file_id)) {
            uncached_files.push(file_id);
        }
        let shared = Some(file.interned.shared_content());
        intern_into_db_with_shared(db, vfs, file_id, shared);
        retention.retain(Arc::clone(&file.interned));

        candidates.insert(
            vfs.file_path(file_id).to_path_buf(),
            vlie_workspace::layout::SourceFingerprint::Loaded {
                hash,
                undecodable: undecodable_clone.clone(),
            },
        );
        if let Some(version) = file.version {
            overrides.insert(file_id, version);
        }
        if let Some(module) = &file.module {
            assignments.insert(file_id, module.clone());
        }
        root_modules.insert(file_id, file.module.clone());
        if let Some(compilation) = &file.compilation {
            by_file.insert(file_id, compilation.clone());
        }
        if file.classpath_incomplete {
            incomplete.insert(file_id);
        } else {
            incomplete.remove(&file_id);
        }
        if synced && !file.trusted {
            unbuilt.insert(file_id);
        } else {
            unbuilt.remove(&file_id);
        }
        hashes.insert(hash);
        sibling_files.push(SiblingFile {
            file_id,
            language: file.language,
            encoding: file.encoding,
            hash,
            undecodable: undecodable_clone,
            disk_mtime: mtime,
            interned: file.interned,
            version: file.version,
            module: file.module,
            compilation: file.compilation,
            classpath_incomplete: file.classpath_incomplete,
            trusted: file.trusted,
        });
        file_ids.push(file_id);
    }

    install_workspace_inputs(
        db,
        vfs,
        WorkspaceInputs {
            workspace_root: &workspace_root,
            workspace_descriptor,
            modules: &modules,
            file_ids: &file_ids,
            keepers,
            overrides,
            default_versions,
            assignments,
            module_dependencies: module_dependencies.clone(),
            by_file,
            incomplete,
            unbuilt,
            placements,
            source_path_roots: Default::default(),
            on_source_path,
            captured: None,
        },
    );

    let layout = layout_header
        .rebase_header(&base_root, &workspace_root, candidates)
        .unwrap_or_default();
    let next_header = layout.clone_header();
    let sibling_base = publish_sibling_base(SiblingBase {
        root: workspace_root,
        model_fingerprint,
        relative_paths,
        files: sibling_files,
        hashes,
        copy_keepers_rel,
        generated_roots_rel,
        scan_template: Some(ScanTemplate {
            source_root_rels,
            encoding_rels,
            default_versions,
            module_dependencies,
            synced,
            layout_header: next_header,
        }),
    });

    AttachReport {
        bootstrap: BootstrapReport {
            model_fingerprint,
            source_roots,
            files_indexed: file_ids,
            model_warning,
            layout,
            working_set,
            file_modules: RootModules::from_map(root_modules),
        },
        sibling_base,
        retention,
        delta_files,
        interned_hits,
        disk_reads,
        uncached_files,
    }
}
