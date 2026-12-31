// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Intern discovered source files and their compilation views.

use super::*;

/// Intern a scan's files into `vfs` and `db` and populate the Salsa
/// [`Workspace`] input, merged with what earlier roots put there.
pub fn apply_workspace_scan<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    scan: WorkspaceScan,
) -> BootstrapReport {
    apply_workspace_scan_with_interner(db, vfs, scan, None).0
}

/// Intern a scan's files into `vfs` and `db`, optionally sharing source texts
/// and derived artifacts through `interner_ctx`.
pub(crate) fn apply_workspace_scan_with_interner<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    scan: WorkspaceScan,
    mut interner_ctx: Option<(
        &crate::interner::ContentInterner,
        crate::interner::InternerPartition,
        &mut crate::interner::SessionRetention,
    )>,
) -> (
    BootstrapReport,
    FxHashMap<FileId, Arc<crate::interner::InternedFile>>,
) {
    let span = tracing::debug_span!(
        "apply_workspace_scan",
        stage = "workspace_bootstrap",
        root = %scan.workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let WorkspaceScan {
        model_fingerprint,
        workspace_root,
        workspace_descriptor,
        modules,
        source_roots,
        discovered,
        mut seeded,
        seeded_namespace,
        mut shared_overrides,
        virtual_paths,
        views,
        path_versions,
        default_versions,
        path_modules,
        path_compilations,
        path_placements,
        classpath_incomplete,
        module_dependencies,
        synced,
        trusted,
        trusted_roots,
        encodings,
        source_path_roots,
        source_path_files,
        captured,
        model_warning,
        mut layout,
        copy_keepers,
        unread: _,
        working_set,
    } = scan;
    let validated_namespace = if seeded.is_empty() {
        None
    } else {
        let preferred_ids = seeded.values().filter_map(|seed| seed.preferred_id);
        match vlie_common::SnapshotIdentityNamespace::validate(discovered.len(), preferred_ids) {
            Ok(namespace) => Some(namespace),
            Err(vlie_common::SnapshotIdentityError::ExceedsFileCountBound { .. })
                if seeded_namespace.is_some_and(|base_ns| {
                    vlie_common::SnapshotIdentityNamespace::validate(
                        base_ns.file_count(),
                        seeded.values().filter_map(|seed| seed.preferred_id),
                    )
                    .is_ok_and(|subset_ns| subset_ns.next_free_id() <= base_ns.next_free_id())
                }) =>
            {
                // The base snapshot was already validated, and the target
                // worktree deleted enough files that surviving IDs exceed the
                // smaller target's density bound. Keep the trusted texts and
                // compact to fresh dense IDs.
                for seed in seeded.values_mut() {
                    seed.preferred_id = None;
                }
                None
            }
            Err(error) => {
                // Reject corrupted or untrusted seeded scan data completely and
                // rebuild from disk through cold discovery without mutating the
                // VFS with any part of the rejected scan.
                tracing::warn!(
                    root = %workspace_root.display(),
                    %error,
                    "rejected corrupted seeded workspace scan; rebuilding via cold discovery"
                );
                let reader = vfs.disk_reader();
                let fresh_scan = discover_workspace(&workspace_root, &reader).read(&reader, || {});
                return apply_workspace_scan_with_interner(db, vfs, fresh_scan, interner_ctx);
            }
        }
    };
    // A file read again later, for a change on disk or a closed editor
    // buffer, decodes as the scan read it (REQ-8268), and one that arrives
    // under a root the build names as source passes the exclusions as the
    // scan's files did.
    vfs.set_source_encodings(encodings);
    vfs.set_trusted_roots(trusted_roots);
    vfs.reserve(discovered.len());
    if let Some(namespace) = &validated_namespace {
        vfs.reserve_snapshot_namespace(namespace);
    }
    let mut file_ids: Vec<FileId> = Vec::with_capacity(discovered.len());
    let mut interned_by_id: FxHashMap<FileId, Arc<crate::interner::InternedFile>> =
        FxHashMap::default();
    let mut shared_by_id: FxHashMap<FileId, vlie_salsa::SharedContent> = FxHashMap::default();
    let mut canonical_dirs: FxHashMap<PathBuf, PathBuf> = FxHashMap::default();
    let mut raw_to_id: FxHashMap<PathBuf, FileId> =
        FxHashMap::with_capacity_and_hasher(discovered.len(), Default::default());
    for (path, language, read) in discovered {
        vlie_common::cancellation::checkpoint();
        let read = match read {
            // REQ-1089: a file that grew past the size limit since the walk
            // is never interned.
            Ok(vlie_vfs::DiskRead::TooLarge) => continue,
            Ok(read) => read,
            Err(e) if vlie_vfs::is_confirmed_absent(e.kind()) => continue,
            Err(e) => {
                layout.record_unread([path.clone()]);
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "skipped a file workspace bootstrap couldn't read"
                );
                continue;
            }
        };
        let seed_entry = seeded.remove(&path);
        let (preferred_id, known_canonical, mut entry) = match seed_entry {
            Some(seed) => (seed.preferred_id, seed.known_canonical, Some(seed.interned)),
            None => (None, virtual_paths.contains(&path), None),
        };
        let read = match read {
            vlie_vfs::DiskRead::Loaded {
                content,
                hash,
                mtime,
                undecodable,
            } => {
                let content = if let Some((interner, partition, retention)) = interner_ctx.as_mut()
                {
                    let interned = entry.take().unwrap_or_else(|| {
                        interner.intern(*partition, hash, map_language(language), content)
                    });
                    let shared_text = interned.content();
                    retention.retain(Arc::clone(&interned));
                    entry = Some(interned);
                    shared_text
                } else {
                    content
                };
                vlie_vfs::DiskRead::Loaded {
                    content,
                    hash,
                    mtime,
                    undecodable,
                }
            }
            vlie_vfs::DiskRead::TooLarge => continue,
        };
        let file_id = if known_canonical
            && let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        {
            let canonical_parent = canonical_dirs
                .entry(parent.to_path_buf())
                .or_insert_with(|| Vfs::canonical_path(parent));
            vfs.intern_known_canonical(canonical_parent.join(name), language, preferred_id)
        } else if preferred_id.is_some() {
            vfs.intern_file_with_id(&path, language, preferred_id)
        } else {
            vfs.intern_file(&path, language)
        };
        let shared_override = shared_overrides.remove(&path);
        raw_to_id.insert(path, file_id);
        vfs.install(file_id, read);
        let shared = entry
            .as_ref()
            .map(crate::interner::InternedFile::shared_content)
            .or(shared_override);
        if let Some(shared) = &shared {
            shared_by_id.insert(file_id, shared.clone());
        }
        intern_into_db_with_shared(db, vfs, file_id, shared);
        if let Some(entry) = entry {
            interned_by_id.insert(file_id, entry);
        }
        file_ids.push(file_id);
    }
    let resolve_id =
        |vfs: &Vfs, path: &Path| raw_to_id.get(path).copied().or_else(|| vfs.lookup(path));

    // ADR-0437: one view of a shared file for each further compilation that
    // compiles it, so every query keyed by the view answers for that
    // compilation.
    let existing_compilations: BTreeMap<FileId, vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    let mut reused_views: FxHashSet<FileId> = FxHashSet::default();
    let interned: FxHashSet<FileId> = file_ids.iter().copied().collect();
    let mut view_compilations: Vec<(FileId, vlie_salsa::CompilationId)> = Vec::new();
    let mut view_versions: Vec<(FileId, Option<TargetVersions>)> = Vec::new();
    let mut view_placements: Vec<(FileId, Option<vlie_salsa::ModulePlacement>)> = Vec::new();
    let mut view_incomplete: Vec<(FileId, bool)> = Vec::new();
    for file_view in views {
        vlie_common::cancellation::checkpoint();
        let Some(file) = resolve_id(vfs, &file_view.path).filter(|file| interned.contains(file))
        else {
            continue;
        };
        let view = vfs
            .ids_of(file)
            .into_iter()
            .skip(1)
            .find(|id| {
                existing_compilations.get(id) == Some(&file_view.compilation)
                    && reused_views.insert(*id)
            })
            .unwrap_or_else(|| vfs.add_view(file));
        let shared = interned_by_id
            .get(&file)
            .map(crate::interner::InternedFile::shared_content)
            .or_else(|| shared_by_id.get(&file).cloned());
        if intern_into_db_with_shared(db, vfs, view, shared) {
            file_ids.push(view);
            view_compilations.push((view, file_view.compilation));
            view_versions.push((view, file_view.versions));
            view_placements.push((view, file_view.placement));
            view_incomplete.push((view, file_view.classpath_incomplete));
        }
    }

    let mut keepers: BTreeSet<FileId> = db
        .workspace()
        .map(|w| w.copy_keepers(db).clone())
        .unwrap_or_default();
    keepers.extend(copy_keepers.iter().filter_map(|path| resolve_id(vfs, path)));

    let mut overrides: BTreeMap<FileId, TargetVersions> = db
        .language_versions()
        .map(|lv| lv.overrides(db).clone())
        .unwrap_or_default();
    for &file_id in &file_ids {
        let canonical = vfs.file_path(file_id);
        if let Some(&versions) = path_versions.get(canonical) {
            overrides.insert(file_id, versions);
        }
    }
    for (view, versions) in view_versions {
        match versions {
            Some(v) => {
                overrides.insert(view, v);
            }
            None => {
                overrides.remove(&view);
            }
        }
    }

    let mut assignments: BTreeMap<FileId, smol_str::SmolStr> = db
        .module_assignments()
        .map(|ma| ma.by_file(db).clone())
        .unwrap_or_default();
    let mut root_modules: FxHashMap<FileId, Option<smol_str::SmolStr>> = file_ids
        .iter()
        .copied()
        .map(|file_id| (file_id, None))
        .collect();
    for (path, id) in &path_modules {
        if let Some(file_id) = resolve_id(vfs, path) {
            assignments.insert(file_id, id.clone());
            root_modules.insert(file_id, Some(id.clone()));
        }
    }
    for (view, compilation) in &view_compilations {
        assignments.insert(*view, compilation.module.clone());
        root_modules.insert(*view, Some(compilation.module.clone()));
    }

    let mut by_file: BTreeMap<FileId, vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| fc.by_file(db).clone())
        .unwrap_or_default();
    for (path, id) in &path_compilations {
        if let Some(file_id) = resolve_id(vfs, path) {
            by_file.insert(file_id, id.clone());
        }
    }
    by_file.extend(view_compilations);

    let scanned: FxHashSet<FileId> = file_ids.iter().copied().collect();
    let view_ids: FxHashSet<FileId> = view_incomplete.iter().map(|(id, _)| *id).collect();
    let mut incomplete: BTreeSet<FileId> = db
        .classpath_completeness()
        .map(|cc| cc.incomplete(db).clone())
        .unwrap_or_default();
    incomplete.retain(|id| !scanned.contains(id));
    for &file_id in &file_ids {
        if view_ids.contains(&file_id) {
            continue;
        }
        let canonical = vfs.file_path(file_id);
        if classpath_incomplete.contains(canonical) {
            incomplete.insert(file_id);
        }
    }
    for (view, is_incomplete) in view_incomplete {
        if is_incomplete {
            incomplete.insert(view);
        }
    }

    let mut unbuilt: BTreeSet<FileId> = db
        .default_build()
        .map(|build| build.unbuilt(db).clone())
        .unwrap_or_default();
    unbuilt.retain(|id| !scanned.contains(id));
    if synced {
        unbuilt.extend(
            file_ids
                .iter()
                .copied()
                .filter(|&id| !trusted.contains(vfs.file_path(id))),
        );
    }

    let mut placements: BTreeMap<FileId, vlie_salsa::ModulePlacement> = db
        .module_placements()
        .map(|p| p.by_file(db).clone())
        .unwrap_or_default();
    for (path, placement) in path_placements {
        if let Some(file_id) = resolve_id(vfs, &path) {
            placements.insert(file_id, placement);
        }
    }
    for (view, placement) in view_placements {
        match placement {
            Some(p) => {
                placements.insert(view, p);
            }
            None => {
                placements.remove(&view);
            }
        }
    }

    let mut on_source_path: BTreeSet<FileId> = db
        .source_paths()
        .map(|p| p.files(db).clone())
        .unwrap_or_default();
    on_source_path.retain(|id| !scanned.contains(id));
    on_source_path.extend(
        source_path_files
            .iter()
            .filter_map(|path| resolve_id(vfs, path))
            .filter(|id| scanned.contains(id)),
    );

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
            module_dependencies,
            by_file,
            incomplete,
            unbuilt,
            placements,
            source_path_roots,
            on_source_path,
            captured,
        },
    );

    span.record("file_count", file_ids.len());
    (
        BootstrapReport {
            model_fingerprint,
            source_roots,
            files_indexed: file_ids,
            model_warning,
            layout,
            working_set,
            file_modules: RootModules::from_map(root_modules),
        },
        interned_by_id,
    )
}
/// Creates the `SourceFile` Salsa input of a `vfs` file whose content the
/// VFS already holds: a scanned file's, installed from its read, or a
/// view's, which shares its file's. Nothing here reads the disk, so the
/// language server applies a scan on its main loop without blocking on I/O.
pub(crate) fn intern_into_db_with_shared<D: Db>(
    db: &mut D,
    vfs: &mut Vfs,
    file_id: FileId,
    shared: Option<vlie_salsa::SharedContent>,
) -> bool {
    // An eager Salsa input must never pair an unloaded `FileContent::Lazy`
    // empty sentinel with a non-empty known `content_hash`.
    if !vfs.has_loaded_text(file_id)
        && (vfs.load_file(file_id).is_err() || !vfs.has_loaded_text(file_id))
    {
        return false;
    }
    let content = vfs.content(file_id);
    let language = map_language(vfs.language(file_id));
    let path = vlie_common::logical_path(vfs.file_path(file_id));
    // A saved file's text is held at MEDIUM, and an editor's text, which a
    // document opened while the workspace was read has, at LOW (REQ-1033).
    let has_overlay = vfs.has_overlay(file_id);
    let durability = if has_overlay {
        salsa::Durability::LOW
    } else {
        salsa::Durability::MEDIUM
    };
    let undecodable = vfs.undecodable(file_id);
    let shared = (!has_overlay).then_some(shared).flatten();
    if db.lookup_file(file_id).is_none() {
        let hash = vfs.content_hash(file_id);
        let hash = if hash.is_unknown() {
            ContentHash::of(&content)
        } else {
            hash
        };
        let sf = vlie_salsa::SourceFile::builder(
            file_id,
            vlie_salsa::SourceText::Loaded(content),
            hash,
            language,
            path,
        )
        .raw_undecodable(undecodable)
        .shared(shared)
        .durability(durability)
        .new(db);
        db.insert_file(file_id, sf);
        db.set_file_durability(file_id, durability);
        return true;
    }
    // `apply_vfs_changes` updates the input a file already has, so an open
    // document or a folder that several roots reach keeps one `SourceFile`
    // (REQ-1032).
    apply_vfs_changes(
        db,
        &[
            VfsChange::create(file_id, content, language, path, durability)
                .decoded_from_disk(undecodable),
        ],
    );
    if let (Some(shared), Some(sf)) = (shared, db.lookup_file(file_id)) {
        sf.set_shared(db)
            .with_durability(durability)
            .to(Some(shared));
    }
    true
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod placement_tests;
