// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Discover and read sources in stable root and file order.

use super::*;

/// Detect the project at `workspace_root`, walk its source roots and read
/// every source file `reader` admits, touching no database.
pub fn scan_workspace(workspace_root: &Path, reader: &vlie_vfs::DiskReader) -> WorkspaceScan {
    discover_workspace_for_read(workspace_root, reader).read(reader, || {})
}

/// What discovering one workspace root found: its modules and the admitted
/// source files in discovery order. Discovery reads and fingerprints files
/// not already covered by a snapshot, sibling seed, or overlay to deduplicate
/// copies; callers that report progress count every root before reading into
/// a [`WorkspaceScan`] (ADR-0469).
pub struct DiscoveredWorkspace {
    pub scan: WorkspaceScan,
    pub files: Vec<(PathBuf, FileLanguage)>,
    pre_read: FxHashMap<PathBuf, std::io::Result<vlie_vfs::DiskRead>>,
}

impl DiscoveredWorkspace {
    /// How many source files reading will read.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Every source file indexing keeps, by the path the walk found it at,
    /// in discovery order: the files under each module's roots the build
    /// compiles, each copy of an earlier file that decodes to the same text left out, and
    /// nothing a pruned resources directory or an exclusion holds.
    pub fn source_files(&self) -> impl Iterator<Item = &Path> {
        self.files.iter().map(|(path, _)| path.as_path())
    }

    /// Read every discovered file through `reader`, each Java file decoded
    /// with its source root's encoding, calling `on_file` after each one.
    /// Reuses reads already performed during cold discovery when available.
    pub fn read(self, reader: &vlie_vfs::DiskReader, mut on_file: impl FnMut()) -> WorkspaceScan {
        let DiscoveredWorkspace {
            mut scan,
            files,
            mut pre_read,
        } = self;
        let span = tracing::debug_span!(
            "read_workspace",
            stage = "workspace_bootstrap",
            root = %scan.workspace_root.display(),
            file_count = tracing::field::Empty,
        );
        let _entered = span.enter();
        let mut reader = reader.clone();
        reader.set_source_encodings(scan.encodings.iter().cloned());
        scan.discovered = files
            .into_iter()
            .map(|(path, language)| {
                let read = pre_read.remove(&path).unwrap_or_else(|| reader.read(&path));
                on_file();
                (path, language, read)
            })
            .collect();
        span.record("file_count", scan.discovered.len());
        scan
    }
}

/// Detect the project at `workspace_root` and walk its source roots for
/// the files `reader` admits, fingerprinting files to deduplicate identical
/// copies without touching any database.
pub fn discover_workspace(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
) -> DiscoveredWorkspace {
    discover_workspace_with_snapshot(workspace_root, reader, None)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ReadRetention {
    Keep,
    Discard,
}

/// Like [`discover_workspace`], retaining the decoded reads performed during
/// cold copy-deduplication so a subsequent [`DiscoveredWorkspace::read`] does
/// not open, decode, and hash every source file a second time.
pub fn discover_workspace_for_read(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
) -> DiscoveredWorkspace {
    discover_modules_inner(
        workspace_root,
        reader,
        resolve_modules_with_overlay(workspace_root, None),
        &FxHashMap::default(),
        None,
        None,
        detected_compiler(),
        ReadRetention::Keep,
    )
}

/// Use validated VFS content identities for files the scanner has read.
pub(crate) fn discover_workspace_with_snapshot(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    snapshot: Option<&vlie_vfs::ScanSnapshot>,
) -> DiscoveredWorkspace {
    let known: FxHashMap<PathBuf, crate::layout::SourceFingerprint> = snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.files)
        .filter_map(|file| {
            Some((
                file.path.clone(),
                crate::layout::SourceFingerprint::from_known(file)?,
            ))
        })
        .collect();
    discover_workspace_with_fingerprints(workspace_root, reader, &known, None, None)
}
/// Discover a workspace while reusing decoded fingerprints from unchanged
/// sibling files whose encoding matches the target root's encoding.
pub fn discover_workspace_with_seeds(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    seeds: &FxHashMap<PathBuf, crate::bootstrap::FileSeed>,
) -> DiscoveredWorkspace {
    discover_workspace_with_fingerprints(
        workspace_root,
        reader,
        &FxHashMap::default(),
        Some(seeds),
        None,
    )
}

/// Discover a workspace as it appears at a Git ref overlay, without mutating
/// the working tree.
pub fn discover_workspace_with_ref_overlay(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    overlay: &VirtualRefOverlay<'_>,
) -> DiscoveredWorkspace {
    discover_workspace_with_fingerprints(
        workspace_root,
        reader,
        &FxHashMap::default(),
        None,
        Some(overlay),
    )
}

/// Bootstrap `workspace_root` with no source file of its own, for text that is
/// checked outside any workspace. Classpath installation is separate.
pub fn bootstrap_without_sources(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    workspace_root: &Path,
) -> BootstrapReport {
    let mut resolved = resolve_modules(workspace_root);
    // The last module is the walk of the root itself; without its root it
    // reads nothing, and no other module is kept.
    resolved.modules.drain(..resolved.modules.len() - 1);
    resolved.synced = false;
    resolved.synced_root_count = 0;
    for module in &mut resolved.modules {
        module.roots.clear();
    }
    let discovered = discover_modules(
        workspace_root,
        &vfs.disk_reader(),
        resolved,
        &FxHashMap::default(),
        None,
        None,
        detected_compiler(),
    );
    let scan = discovered.read(&vfs.disk_reader(), || {});
    apply_workspace_scan(db, vfs, scan)
}

fn discover_workspace_with_fingerprints(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    known_snapshot: &FxHashMap<PathBuf, crate::layout::SourceFingerprint>,
    seeds: Option<&FxHashMap<PathBuf, crate::bootstrap::FileSeed>>,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> DiscoveredWorkspace {
    discover_modules(
        workspace_root,
        reader,
        resolve_modules_with_overlay(workspace_root, overlay),
        known_snapshot,
        seeds,
        overlay,
        detected_compiler(),
    )
}

impl ResolvedModules {
    /// Extract deduplicated `(source_roots, encodings, trusted_roots)` tables
    /// shared by full discovery and fast sibling attach.
    pub fn root_tables(
        &self,
    ) -> (
        Vec<PathBuf>,
        Vec<(PathBuf, vlie_vfs::SourceEncoding)>,
        Vec<PathBuf>,
    ) {
        let mut walked = FxHashSet::default();
        let source_roots: Vec<PathBuf> = self
            .modules
            .iter()
            .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
            .filter(|path| walked.insert(path.clone()))
            .collect();
        // ADR-0546: a root's Java files decode with the encoding its first
        // module's `-encoding` names, as that module keeps the root's files. A
        // source path entry's files decode with it too, because javac reads
        // them with the compilation's `-encoding` (ADR-0570).
        let mut encoded = FxHashSet::default();
        let encodings: Vec<(PathBuf, vlie_vfs::SourceEncoding)> = self
            .modules
            .iter()
            .flat_map(|m| {
                let encoding = vlie_vfs::SourceEncoding::javac(
                    m.javac.as_ref().and_then(|javac| javac.encoding.as_deref()),
                );
                m.roots
                    .iter()
                    .map(|r| r.path.clone())
                    .chain(m.source_path_entries().into_iter().cloned())
                    .map(move |path| (path, encoding.clone()))
            })
            .filter(|(path, _)| encoded.insert(path.clone()))
            .collect();
        let trusted_roots: Vec<PathBuf> = self
            .modules
            .iter()
            .take(self.synced_root_count)
            .flat_map(|m| m.roots.iter().map(|r| r.path.clone()))
            .chain(
                self.modules
                    .iter()
                    .flat_map(|m| m.source_path_entries().into_iter().cloned()),
            )
            .collect();
        (source_roots, encodings, trusted_roots)
    }
}

/// Walk the source roots of `resolved`'s modules under `workspace_root`.
pub(super) fn discover_modules(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    resolved: ResolvedModules,
    known_snapshot: &FxHashMap<PathBuf, crate::layout::SourceFingerprint>,
    seeds: Option<&FxHashMap<PathBuf, crate::bootstrap::FileSeed>>,
    overlay: Option<&VirtualRefOverlay<'_>>,
    detected: vlie_core::JavaVersion,
) -> DiscoveredWorkspace {
    discover_modules_inner(
        workspace_root,
        reader,
        resolved,
        known_snapshot,
        seeds,
        overlay,
        detected,
        ReadRetention::Discard,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal discovery entry point threading optional snapshot, seed, overlay, and retain-reads state"
)]
fn discover_modules_inner(
    workspace_root: &Path,
    reader: &vlie_vfs::DiskReader,
    mut resolved: ResolvedModules,
    known_snapshot: &FxHashMap<PathBuf, crate::layout::SourceFingerprint>,
    seeds: Option<&FxHashMap<PathBuf, crate::bootstrap::FileSeed>>,
    overlay: Option<&VirtualRefOverlay<'_>>,
    detected: vlie_core::JavaVersion,
    retention: ReadRetention,
) -> DiscoveredWorkspace {
    let span = tracing::debug_span!(
        "discover_workspace",
        stage = "workspace_bootstrap",
        root = %workspace_root.display(),
        file_count = tracing::field::Empty,
    );
    let _entered = span.enter();
    let (source_roots, encodings, trusted_roots) = resolved.root_tables();
    let modules = &resolved.modules;

    let mut dedup_reader = reader.clone();
    dedup_reader.set_source_encodings(encodings.iter().cloned());
    let mut pre_read: FxHashMap<PathBuf, std::io::Result<vlie_vfs::DiskRead>> =
        FxHashMap::default();
    let mut fingerprint_of = |path: &Path| {
        if let Some(bytes) = overlay.and_then(|overlay| overlay.files.get(path)) {
            return match dedup_reader.decode_bytes(path, bytes) {
                vlie_vfs::DiskRead::Loaded {
                    hash, undecodable, ..
                } => crate::layout::SourceFingerprint::Loaded { hash, undecodable },
                vlie_vfs::DiskRead::TooLarge => crate::layout::SourceFingerprint::TooLarge,
            };
        }
        if let Some(shared) = overlay
            .and_then(|overlay| overlay.working_tree)
            .and_then(|wt| wt.get(path))
            && shared.encoding == dedup_reader.encoding_for(path)
        {
            return crate::layout::SourceFingerprint::Loaded {
                hash: shared.hash,
                undecodable: shared.undecodable.clone(),
            };
        }
        if let Some(fp) = known_snapshot.get(path) {
            return fp.clone();
        }
        if let Some(seed) = seeds.and_then(|map| map.get(path))
            && seed.encoding == dedup_reader.encoding_for(path)
        {
            return crate::layout::SourceFingerprint::Loaded {
                hash: seed.hash,
                undecodable: seed.undecodable.clone(),
            };
        }
        if retention == ReadRetention::Keep {
            let read = dedup_reader.read(path);
            let fp = match &read {
                Ok(vlie_vfs::DiskRead::Loaded {
                    hash, undecodable, ..
                }) => crate::layout::SourceFingerprint::Loaded {
                    hash: *hash,
                    undecodable: undecodable.clone(),
                },
                Ok(vlie_vfs::DiskRead::TooLarge) => crate::layout::SourceFingerprint::TooLarge,
                Err(error) => crate::layout::SourceFingerprint::Unreadable(error.kind()),
            };
            pre_read.insert(path.to_path_buf(), read);
            return fp;
        }
        crate::layout::SourceFingerprint::read(&dedup_reader, path)
    };

    let catch_all_index = modules.len() - 1;

    // Walk each module's roots separately (rather than flattening first) so every
    // discovered file can be tagged with its owning module's detected versions —
    // a multi-module workspace can have different `sourceCompatibility` per module.
    let mut discovered: Vec<(PathBuf, FileLanguage)> = Vec::new();
    let mut path_versions: BTreeMap<PathBuf, TargetVersions> = BTreeMap::new();
    // A file no toolchain claims compiles with the detected JDK's javac,
    // which decides the class-file versions it reads (REQ-9472).
    let default_versions = TargetVersions {
        java_compiler: detected,
        ..TargetVersions::default()
    };
    let mut path_modules: BTreeMap<PathBuf, smol_str::SmolStr> = BTreeMap::new();
    let mut path_compilations: BTreeMap<PathBuf, vlie_salsa::CompilationId> = BTreeMap::new();
    let mut path_placements: BTreeMap<PathBuf, vlie_salsa::ModulePlacement> = BTreeMap::new();
    // The paths a further compilation compiles (either another compilation of
    // the same module or another synced module sharing a physical source root),
    // each with that compilation's own metadata, in discovery order.
    let mut views: Vec<FileView> = Vec::new();
    // Membership is independent of the order in which the views are emitted.
    let mut view_keys = FxHashSet::default();
    let mut classpath_incomplete: FxHashSet<PathBuf> = FxHashSet::default();
    // A path discovered under an explicitly synced module's own source root
    // (`.vlie/project.json`, `idx < resolved.synced_root_count`) is
    // authoritative — the real build tool named this exact directory as
    // source, generated or not (`target/generated-sources/annotations`,
    // `build/generated/...`). The generic `target/`/`build/` exclusion
    // heuristic `DiskReader::admits` applies to everything else exists
    // to keep an *unconfigured* recursive scan from indexing raw build
    // output; it must not override an explicit source root the sync step
    // deliberately reported, or annotation-processor-generated code (real,
    // analyzable source once it exists on disk) never enters the workspace
    // at all — see the "Match/API DSL" false-positive family this exact gap
    // caused (`$Cons`/`$Nil`/`$Developer` unresolved despite the generated
    // file existing and even being listed in `project.json`).
    let mut trusted: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen = FxHashSet::default();
    // Byte-identical files reached through different source roots are one file
    // analyzed several times. guava's `LocalCache.java` appears four times —
    // once in `guava/src` and three more under `guava-gwt/target/`, because the
    // GWT module republishes the same sources — and every copy is lowered,
    // inferred and reported independently.
    //
    // Keying on content rather than path is what catches that: the paths differ,
    // the work does not. The first path wins, so which copy survives is decided
    // by module and root order, not by filesystem enumeration order.
    let mut by_content: FxHashMap<u64, CopyKeeper> = FxHashMap::default();
    // Deduplication reads each file as indexing will, through the VFS's
    // reader with each root's encoding (REQ-1008).
    let mut copy_keepers: FxHashSet<PathBuf> = FxHashSet::default();
    let mut candidates = BTreeMap::new();
    let mut unread: Vec<PathBuf> = Vec::new();
    // The compilation edge beside each module edge a lost copy adds, so the
    // compilation that lost the file still sees the one that kept it.
    let mut copy_edges: Vec<(vlie_salsa::CompilationId, vlie_salsa::CompilationId)> = Vec::new();
    // Many copied files can add the same edge; retain only its first occurrence.
    let mut seen_copy_edges = FxHashSet::default();
    let mut add_copy_edge = |from: vlie_salsa::CompilationId, to: vlie_salsa::CompilationId| {
        if seen_copy_edges.insert((from.clone(), to.clone())) {
            copy_edges.push((from, to));
        }
    };
    // ADR-0387: the edges of each module whose edges the project model
    // states. A module that loses a file to an earlier module's copy, by path
    // or by content, still compiles against that file, so it gains an edge to
    // the module that kept it.
    let mut module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> = modules
        .iter()
        .filter_map(|m| Some((m.id.clone()?, m.deps.clone()?)))
        .collect();
    // Per-compilation edges stated by the project model, before any shared
    // copy adds a module edge, so `shares_copy` never conflates `test` /
    // `archTest` dependencies with `main`.
    let stated_compilation_edges: BTreeMap<
        vlie_salsa::CompilationId,
        Vec<vlie_salsa::CompilationId>,
    > = modules
        .iter()
        .filter(|m| m.deps.is_some())
        .flat_map(|m| {
            let id = m.id.clone();
            m.compilation_deps.iter().filter_map(move |(comp, deps)| {
                Some((
                    vlie_salsa::CompilationId {
                        module: id.clone()?,
                        name: comp.clone(),
                    },
                    deps.clone(),
                ))
            })
        })
        .collect();
    let mut add_edge = |from: &Option<smol_str::SmolStr>, to: Option<&smol_str::SmolStr>| {
        if let (Some(from), Some(to)) = (from, to)
            && from != to
            && let Some(deps) = module_dependencies.get_mut(from)
            && !deps.contains(to)
        {
            deps.push(to.clone());
        }
    };
    // ADR-0570: each module's source path, as logical paths, and the files
    // on it that no compiled root holds.
    let mut source_path_roots = SourcePathRoots::default();
    let mut source_path_files: FxHashSet<PathBuf> = FxHashSet::default();
    let mut order = crate::layout::SourceOrder::default();
    let mut shares_copy_cache: FxHashMap<
        (vlie_salsa::CompilationId, vlie_salsa::CompilationId),
        bool,
    > = FxHashMap::default();
    for (idx, module) in modules.iter().enumerate() {
        vlie_runtime::cancellation::checkpoint();
        // The source path is walked after every module's compiled roots, so
        // a compiled file keeps its path and wins a name it shares with a
        // source path file, and before the catch-all, which would compile
        // what it finds.
        if idx == catch_all_index {
            for module in modules {
                let Some(id) = &module.id else {
                    continue;
                };
                let canonical_of = |entry: &PathBuf| {
                    if overlay.is_some() {
                        Vfs::canonical_path(entry)
                    } else {
                        std::fs::canonicalize(entry).unwrap_or_else(|_| entry.clone())
                    }
                };
                let logical = |entries: &Vec<PathBuf>| -> Vec<smol_str::SmolStr> {
                    entries
                        .iter()
                        .map(|entry| vlie_core::logical_path(&canonical_of(entry)))
                        .collect()
                };
                if let Some(entries) = &module.source_path {
                    source_path_roots
                        .by_module
                        .insert(id.clone(), logical(entries));
                }
                for (name, entries) in &module.compilation_source_paths {
                    source_path_roots.by_compilation.insert(
                        vlie_salsa::CompilationId {
                            module: id.clone(),
                            name: name.clone(),
                        },
                        entries.as_ref().map(logical),
                    );
                }
                for entry in module.source_path_entries() {
                    let canonical = canonical_of(entry);
                    order.push_root(
                        entry.clone(),
                        canonical.clone(),
                        true,
                        true,
                        SourceFilter::default(),
                    );
                    for (path, language) in
                        walk_source_files_with_overlay(&canonical, None, &mut unread, overlay)
                    {
                        if language != FileLanguage::Java || !seen.insert(path.clone()) {
                            continue;
                        }
                        if let Some(versions) =
                            source_path_target_versions(module, default_versions)
                        {
                            path_versions.insert(path.clone(), versions);
                        }
                        path_modules.insert(path.clone(), id.clone());
                        trusted.insert(path.clone());
                        source_path_files.insert(path.clone());
                        candidates
                            .entry(path.clone())
                            .or_insert_with(|| fingerprint_of(&path));
                        discovered.push((path, language));
                    }
                }
            }
        }
        for root in &module.roots {
            let canonical = if overlay.is_some() {
                Vfs::canonical_path(&root.path)
            } else {
                root.path
                    .canonicalize()
                    .unwrap_or_else(|_| root.path.clone())
            };
            let root_trusted = idx < resolved.synced_root_count;
            order.push_root(
                root.path.clone(),
                canonical.clone(),
                root_trusted,
                false,
                root.filter.clone(),
            );
            let prune_reader = (!root_trusted).then_some(reader);
            for (path, language) in
                walk_source_files_with_overlay(&canonical, prune_reader, &mut unread, overlay)
            {
                // A file the build's compiler skips belongs to no module of
                // this root, so a later one, the catch-all at the last, takes
                // it as a file outside the default build (REQ-9760).
                if !root.compiles(&canonical, &path) {
                    continue;
                }
                let root_javac = root
                    .compilation
                    .as_deref()
                    .and_then(|name| module.compilation_javac.get(name))
                    .or(module.javac.as_ref());
                let current_compilation = match (&module.id, &root.compilation) {
                    (Some(id), Some(name)) => Some(vlie_salsa::CompilationId {
                        module: id.clone(),
                        name: name.clone(),
                    }),
                    _ => None,
                };
                if seen.contains(&path) {
                    // ADR-0437: another compilation of the same module, or
                    // another synced module sharing the same physical source
                    // root, gets its own compilation view. Trailing convention
                    // modules (`idx >= resolved.synced_root_count`) must not
                    // mint views for files already claimed by a synced module.
                    let cross_module_synced =
                        idx < resolved.synced_root_count && trusted.contains(&path);
                    let view = current_compilation.clone().filter(|c| {
                        path_modules.get(&path) == Some(&c.module) || cross_module_synced
                    });
                    match view {
                        Some(compilation) => {
                            let new = path_compilations.get(&path) != Some(&compilation)
                                && view_keys.insert((path.clone(), compilation.clone()));
                            if new {
                                let versions = root_target_versions(module, root, default_versions);
                                let placement = root_module_placement(
                                    module,
                                    root,
                                    root_javac,
                                    &path,
                                    workspace_root,
                                );
                                views.push(FileView {
                                    path: path.clone(),
                                    compilation,
                                    versions,
                                    placement,
                                    classpath_incomplete: module.classpath_incomplete
                                        || root.classpath_incomplete,
                                });
                            }
                        }
                        None => {
                            add_edge(&module.id, path_modules.get(&path));
                            if let (Some(from), Some(to)) =
                                (current_compilation, path_compilations.get(&path))
                            {
                                add_copy_edge(from, to.clone());
                            }
                        }
                    }
                    continue;
                }
                // Identical files patched into two modules are two classes,
                // so the placement `--patch-module` gives counts too, whether
                // stated on the module or on this root's compilation.
                let patched = module.java_module.clone().or_else(|| {
                    root_javac
                        .and_then(|javac| {
                            javac.patched_module_with(
                                &path,
                                workspace_root,
                                &vlie_runtime::OsPathProbe,
                            )
                        })
                        .map(|name| vlie_project_model::JavaModulePlacement::Patch {
                            name: name.to_string(),
                        })
                });
                // A copy is the same work only where its names mean the same
                // classes: a compilation that compiles against the keeper's
                // compilation anyway (and whose own dependents also reach the
                // keeper), as guava-gwt republishes `:guava`'s sources. A
                // compilation that only shares a test-only edge or exposes the
                // type to dependents that cannot reach the keeper keeps its
                // copy.
                // Skip excluded paths before fingerprinting and recording
                // candidates so excluded build outputs never inflate
                // `SourceLayout::candidates` or trigger redundant disk reads.
                if !reader.admits(&path, root_trusted) {
                    continue;
                }
                let fingerprint = candidates
                    .entry(path.clone())
                    .or_insert_with(|| fingerprint_of(&path));
                if let Some(keeper) = earlier_copy_owner(
                    fingerprint,
                    &path,
                    patched.as_ref(),
                    &mut by_content,
                    &current_compilation,
                ) && match (&current_compilation, keeper.compilation.as_ref()) {
                    (Some(cur), Some(keep)) => *shares_copy_cache
                        .entry((cur.clone(), keep.clone()))
                        .or_insert_with(|| {
                            shares_copy(&stated_compilation_edges, &current_compilation, Some(keep))
                        }),
                    _ => true,
                } {
                    let owner = keeper.compilation;
                    let owner_module = owner.as_ref().map(|c| &c.module);
                    add_edge(&module.id, owner_module);
                    if let (Some(from), Some(to)) = (current_compilation, owner) {
                        add_copy_edge(from, to);
                    }
                    copy_keepers.insert(keeper.path);
                    continue;
                }
                seen.insert(path.clone());
                // Only a module that actually detected a version (REQ-3311)
                // becomes a per-file override. `module.versions` defaults to
                // `TargetVersions::default()` when nothing was detected — a
                // module with no declared `sourceCompatibility`, or the
                // catch-all — and `LanguageVersions::resolve` prefers an
                // override to the default, so recording one unconditionally
                // for every file made the `.vlie.toml` `[project]` default
                // `apply_language_versions` sets afterward unreachable.
                if let Some(versions) = root_target_versions(module, root, default_versions) {
                    path_versions.insert(path.clone(), versions);
                }
                if let Some(id) = &module.id {
                    path_modules.insert(path.clone(), id.clone());
                    if let Some(compilation) = current_compilation {
                        path_compilations.insert(path.clone(), compilation);
                    }
                }
                if let Some(placement) =
                    root_module_placement(module, root, root_javac, &path, workspace_root)
                {
                    path_placements.insert(path.clone(), placement);
                }
                if module.classpath_incomplete || root.classpath_incomplete {
                    classpath_incomplete.insert(path.clone());
                }
                if idx < resolved.synced_root_count {
                    trusted.insert(path.clone());
                }
                discovered.push((path, language));
            }
        }
    }

    if !copy_edges.is_empty() {
        let module_idx: FxHashMap<smol_str::SmolStr, usize> = resolved
            .modules
            .iter()
            .enumerate()
            .filter_map(|(i, m)| Some((m.id.clone()?, i)))
            .collect();
        for (from, to) in copy_edges {
            if from.module == to.module {
                continue;
            }
            if let Some(&i) = module_idx.get(&from.module)
                && let Some(compilation) = resolved.modules[i].compilations.get_mut(&from.name)
                && !compilation.depends_on.contains(&to)
            {
                compilation.depends_on.push(to);
            }
        }
    }

    // Reading is the scan's costliest part, so it reads only what indexing
    // keeps: a path the build names as source, or one no exclusion covers,
    // within the size limit, since no larger file is interned (REQ-1089).
    let files: Vec<_> = discovered
        .into_iter()
        .filter(|(path, _)| {
            let fits = if let Some(bytes) = overlay.and_then(|overlay| overlay.files.get(path)) {
                bytes.len() as u64 <= reader.max_file_size()
            } else if let Some(fp) = candidates.get(path) {
                !matches!(fp, crate::layout::SourceFingerprint::TooLarge)
            } else {
                reader.fits(path)
            };
            reader.admits(path, trusted.contains(path)) && fits
        })
        .collect();
    let mut layout = SourceLayout::new(
        &resolved.modules,
        &layout::ScanContext {
            workspace_root,
            default_versions,
            synced: resolved.synced,
            synced_root_count: resolved.synced_root_count,
        },
        order,
        candidates,
    );
    let mut reader = reader.clone();
    reader.set_trusted_roots(trusted_roots.iter().cloned());
    layout.record_unread(unread.iter().filter(|path| !reader.prunes(path)).cloned());
    let unread_files: Vec<_> = files
        .iter()
        .filter(|(path, _)| layout.unread_candidate(path))
        .map(|(path, _)| path.clone())
        .collect();
    layout.record_unread(unread_files);
    span.record("file_count", files.len());
    DiscoveredWorkspace {
        scan: WorkspaceScan {
            model_fingerprint: resolved.model_fingerprint,
            workspace_root: workspace_root
                .canonicalize()
                .unwrap_or_else(|_| workspace_root.to_path_buf()),
            workspace_descriptor: resolved.workspace_descriptor,
            synced: resolved.synced,
            modules: resolved.modules,
            source_roots,
            discovered: Vec::new(),
            seeded: FxHashMap::default(),
            seeded_namespace: None,
            shared_overrides: FxHashMap::default(),
            virtual_paths: overlay
                .map(|overlay| overlay.files.keys().cloned().collect())
                .unwrap_or_default(),
            views,
            path_versions,
            default_versions,
            path_modules,
            path_compilations,
            path_placements,
            classpath_incomplete,
            module_dependencies,
            trusted,
            trusted_roots,
            encodings,
            source_path_roots,
            source_path_files,
            captured: vlie_sync_core::capture::load_captured(workspace_root),
            model_warning: resolved.model_warning,
            layout,
            copy_keepers,
            unread,
            working_set: resolved.working_set,
        },
        files,
        pre_read,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod generated_tests;
