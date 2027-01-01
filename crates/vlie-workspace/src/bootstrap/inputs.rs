// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Install workspace-level Salsa inputs after file interning.

use super::*;

/// Fills the outside-diagnostics input from a sync's capture, merged with
/// what earlier roots put there (ADR-0592). An entry whose file the
/// workspace doesn't hold, or whose hash doesn't read, is dropped: the
/// capture is the build's output, checked again where it enters.
fn apply_captured(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    captured: vlie_project::sync::capture::CapturedModel,
    remap: &FxHashMap<smol_str::SmolStr, smol_str::SmolStr>,
) {
    let mut entries: Vec<vlie_salsa::ExternalDiagnostic> = db
        .external_diagnostics()
        .map(|e| e.entries(db).to_vec())
        .unwrap_or_default();
    let mut generated_classes: Vec<vlie_salsa::GeneratedClassFile> = db
        .external_diagnostics()
        .map(|e| e.generated_classes(db).to_vec())
        .unwrap_or_default();
    let provenance = smol_str::SmolStr::new(captured.synced_at.as_deref().unwrap_or("unknown"));
    for compilation in captured.compilations {
        let module = compilation.module.map(|m| {
            let id = smol_str::SmolStr::from(m);
            remap.get(&id).cloned().unwrap_or(id)
        });
        // ADR-0605: each class file a processor generated, read from the
        // class output directory that holds it, keyed by its own content.
        for class in &compilation.generated {
            let class_path = format!("{}.class", class.name.replace('.', "/"));
            let file = Path::new(&class.file);
            let root = class
                .name
                .split('.')
                .try_fold(file, |path, _| path.parent());
            let Some(root) =
                root.filter(|root| vlie_common::join_path(root, Path::new(&class_path)) == file)
            else {
                continue;
            };
            let Some(hash) = compute_authorized_file_hash(file) else {
                continue;
            };
            generated_classes.push(vlie_salsa::GeneratedClassFile {
                module: module.clone(),
                name: smol_str::SmolStr::new(&class.name),
                root: vlie_salsa::JarEntry::new(root.to_path_buf(), hash),
                class_path: smol_str::SmolStr::new(class_path),
            });
        }
        for d in compilation.diagnostics {
            let position = match &d.file {
                Some(file) => {
                    let Some(file_id) = vfs.lookup(Path::new(file)) else {
                        continue;
                    };
                    let Some(text_hash) = d
                        .text_hash
                        .as_deref()
                        .and_then(vlie_common::ContentHash::from_hex)
                    else {
                        continue;
                    };
                    Some(vlie_salsa::ExternalPosition {
                        file: file_id,
                        line: d.line,
                        column: d.column,
                        offset_utf16: d.offset,
                        text_hash,
                    })
                }
                None => None,
            };
            entries.push(vlie_salsa::ExternalDiagnostic {
                producer: if d.kotlinc {
                    vlie_salsa::Producer::BuildKotlinc
                } else {
                    vlie_salsa::Producer::BuildJavac {
                        processor: d.processor.map(smol_str::SmolStr::from),
                    }
                },
                key: smol_str::SmolStr::new(&d.key),
                error: d.kind == "ERROR",
                position,
                module: module.clone(),
                message: smol_str::SmolStr::new(&d.message),
                provenance: provenance.clone(),
            });
        }
    }
    let input = vlie_salsa::ExternalDiagnostics::builder(entries.into(), generated_classes.into())
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_external_diagnostics(input);
}
/// Workspace-level Salsa inputs installed by both full scans and fast sibling
/// attaches so both paths maintain one single source of truth.
pub(crate) struct WorkspaceInputs<'a> {
    pub(crate) workspace_root: &'a Path,
    pub(crate) workspace_descriptor: Option<PathBuf>,
    pub(crate) modules: &'a [ModuleRoots],
    pub(crate) file_ids: &'a [FileId],
    pub(crate) keepers: BTreeSet<FileId>,
    pub(crate) overrides: BTreeMap<FileId, TargetVersions>,
    pub(crate) default_versions: TargetVersions,
    pub(crate) assignments: BTreeMap<FileId, smol_str::SmolStr>,
    pub(crate) module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    pub(crate) by_file: BTreeMap<FileId, vlie_salsa::CompilationId>,
    pub(crate) incomplete: BTreeSet<FileId>,
    pub(crate) unbuilt: BTreeSet<FileId>,
    pub(crate) placements: BTreeMap<FileId, vlie_salsa::ModulePlacement>,
    pub(crate) source_path_roots: SourcePathRoots,
    pub(crate) on_source_path: BTreeSet<FileId>,
    pub(crate) captured: Option<vlie_project::sync::capture::CapturedModel>,
}

pub(crate) fn install_workspace_inputs(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    inputs: WorkspaceInputs<'_>,
) {
    let WorkspaceInputs {
        workspace_root,
        workspace_descriptor,
        modules,
        file_ids,
        keepers,
        overrides,
        default_versions,
        mut assignments,
        module_dependencies,
        mut by_file,
        incomplete,
        unbuilt,
        placements,
        mut source_path_roots,
        on_source_path,
        captured,
    } = inputs;

    let root_id = vlie_common::logical_path(workspace_root);
    // Disambiguate module IDs that collide with modules already installed by
    // another workspace root so each root retains independent compiler
    // options, build descriptors, compilations, and working-set filtering
    // regardless of workspace-folder installation order (`REQ-9907`).
    let has_other_root = db
        .module_assignments()
        .is_some_and(|ma| ma.workspace_roots(db).iter().any(|root| *root != root_id));
    let mut remap: FxHashMap<smol_str::SmolStr, smol_str::SmolStr> = FxHashMap::default();
    if has_other_root {
        let mut existing_ids: FxHashSet<smol_str::SmolStr> = FxHashSet::default();
        if let Some(opts) = db.compiler_options() {
            existing_ids.extend(opts.by_module(db).keys().cloned());
            existing_ids.extend(opts.descriptors(db).keys().cloned());
        }
        if let Some(fc) = db.file_compilations() {
            existing_ids.extend(fc.compilations(db).keys().map(|c| c.module.clone()));
        }
        if let Some(ma) = db.module_assignments() {
            existing_ids.extend(ma.dependencies(db).keys().cloned());
        }
        for module in modules {
            if let Some(id) = &module.id
                && existing_ids.contains(id)
            {
                let qualified = smol_str::format_smolstr!("{root_id}\0{id}");
                remap.insert(id.clone(), qualified);
            }
        }
    }
    let map_id = |id: &smol_str::SmolStr| remap.get(id).cloned().unwrap_or_else(|| id.clone());
    if !remap.is_empty() {
        let root_files: FxHashSet<FileId> = file_ids.iter().copied().collect();
        for (file, module) in &mut assignments {
            if root_files.contains(file)
                && let Some(qualified) = remap.get(module)
            {
                *module = qualified.clone();
            }
        }
        for (file, comp) in &mut by_file {
            if root_files.contains(file)
                && let Some(qualified) = remap.get(&comp.module)
            {
                comp.module = qualified.clone();
            }
        }
    }
    let module_dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> =
        if remap.is_empty() {
            module_dependencies
        } else {
            module_dependencies
                .into_iter()
                .map(|(k, deps)| (map_id(&k), deps.iter().map(&map_id).collect()))
                .collect()
        };
    source_path_roots.qualify(&remap);

    let existing = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    let all_files: Arc<[FileId]> = if existing.is_empty() {
        Arc::from(file_ids)
    } else {
        // Deduplicate keeping first-seen order: when two files declare the same
        // type, the earlier one wins, so the order must not change between runs.
        let mut listed = FxHashSet::default();
        existing
            .into_iter()
            .chain(file_ids.iter().copied())
            .filter(|&id| listed.insert(id))
            .collect()
    };
    let workspace = Workspace::builder(all_files)
        .copy_keepers(keepers)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_workspace(workspace);

    let detected = default_versions.java_compiler;
    let default_versions = TargetVersions {
        java_compiler: detected.max(default_versions.java),
        ..default_versions
    };
    let language_versions = LanguageVersions::builder(overrides, default_versions)
        .detected_compiler(Some(detected))
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_language_versions(language_versions);

    let mut declared_modules: BTreeMap<smol_str::SmolStr, smol_str::SmolStr> = db
        .module_assignments()
        .map(|ma| ma.declared_modules(db).clone())
        .unwrap_or_default();
    for module in modules {
        if let (Some(id), Some(name)) = (&module.id, &module.declared_java_module) {
            declared_modules.insert(map_id(id), name.clone());
        }
    }
    let mut dependencies: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>> = db
        .module_assignments()
        .map(|ma| ma.dependencies(db).clone())
        .unwrap_or_default();
    dependencies.extend(module_dependencies);
    let mut generated = db
        .module_assignments()
        .map(|ma| ma.generated_roots(db).clone())
        .unwrap_or_default();
    for root in modules
        .iter()
        .flat_map(|m| &m.roots)
        .filter(|r| r.generated)
    {
        let path = root
            .path
            .canonicalize()
            .unwrap_or_else(|_| root.path.clone());
        generated.insert(vlie_common::logical_path(&path));
    }
    let mut workspace_roots = db
        .module_assignments()
        .map(|ma| ma.workspace_roots(db).clone())
        .unwrap_or_default();
    workspace_roots.insert(vlie_common::logical_path(workspace_root));
    let module_assignments = vlie_salsa::ModuleAssignments::builder(assignments, dependencies)
        .workspace_roots(workspace_roots)
        .generated_roots(generated)
        .declared_modules(declared_modules)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_module_assignments(module_assignments);

    let (mut compilations, mut tests, mut jar_releases) = db
        .file_compilations()
        .map(|fc| {
            (
                fc.compilations(db).clone(),
                fc.tests(db).clone(),
                fc.jar_releases(db).clone(),
            )
        })
        .unwrap_or_default();
    let (
        mut options,
        mut compilation_options,
        mut descriptors,
        mut unpinned_modules,
        mut unpinned_compilations,
        mut module_names,
    ) = db
        .compiler_options()
        .map(|o| {
            (
                o.by_module(db).clone(),
                o.by_compilation(db).clone(),
                o.descriptors(db).clone(),
                o.unpinned_modules(db).clone(),
                o.unpinned_compilations(db).clone(),
                o.module_names(db).clone(),
            )
        })
        .unwrap_or_default();
    for (raw, qualified) in &remap {
        module_names.insert(qualified.clone(), raw.clone());
    }
    let replaced_modules: FxHashSet<smol_str::SmolStr> = modules
        .iter()
        .filter_map(|m| m.id.as_ref().map(&map_id))
        .collect();
    if !replaced_modules.is_empty() {
        compilation_options
            .retain(|c: &vlie_salsa::CompilationId, _| !replaced_modules.contains(&c.module));
    }
    descriptors.remove(&root_id);
    for module in modules {
        let mapped = module.id.as_ref().map(&map_id);
        if let (Some(id), Some(javac)) = (&mapped, &module.javac) {
            options.insert(id.clone(), Arc::clone(javac));
        }
        if let Some(id) = &mapped {
            unpinned_modules.remove(id);
            if module.unpinned_module {
                unpinned_modules.insert(id.clone());
            }
            for (name, compilation) in &module.compilations {
                let key = vlie_salsa::CompilationId {
                    module: id.clone(),
                    name: name.clone(),
                };
                if module.unpinned.contains(name) {
                    unpinned_compilations.insert(key.clone());
                } else {
                    unpinned_compilations.remove(&key);
                }
                if let Some(&release) = module.jar_releases.get(name) {
                    jar_releases.insert(key.clone(), release);
                }
                if module.tests.contains(name) {
                    tests.insert(key.clone());
                } else {
                    tests.remove(&key);
                }
                let mut compilation = compilation.clone();
                if !remap.is_empty() {
                    for dep in &mut compilation.depends_on {
                        if let Some(qualified) = remap.get(&dep.module) {
                            dep.module = qualified.clone();
                        }
                    }
                }
                compilations.insert(key, compilation);
            }
            for (name, javac) in &module.compilation_javac {
                let compilation = vlie_salsa::CompilationId {
                    module: id.clone(),
                    name: name.clone(),
                };
                compilation_options.insert(compilation, Arc::clone(javac));
            }
        }
        if let (Some(id), Some(descriptor)) = (&mapped, &module.descriptor) {
            descriptors.insert(id.clone(), descriptor.clone());
        }
    }
    if let Some(descriptor) = workspace_descriptor {
        descriptors.insert(root_id, descriptor);
    }
    let processor_archives =
        processor_archives(options.values().chain(compilation_options.values()));
    let compiler_options = vlie_salsa::CompilerOptions::builder(
        options,
        compilation_options,
        Arc::default(),
        descriptors,
        processor_archives,
    )
    .unpinned_compilations(unpinned_compilations)
    .unpinned_modules(unpinned_modules)
    .module_names(module_names)
    .durability(vlie_salsa::Durability::HIGH)
    .new(db);
    db.set_compiler_options(compiler_options);
    if let Some(captured) = captured {
        apply_captured(db, vfs, captured, &remap);
    }
    let file_compilations = vlie_salsa::FileCompilations::builder(by_file, compilations)
        .tests(tests)
        .jar_releases(jar_releases)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_file_compilations(file_compilations);

    let classpath_completeness = ClasspathCompleteness::builder(incomplete)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_classpath_completeness(classpath_completeness);

    let default_build = vlie_salsa::DefaultBuild::builder(unbuilt)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_default_build(default_build);

    let module_placements = vlie_salsa::ModulePlacements::builder(placements)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_module_placements(module_placements);

    let (mut by_module, default_entries, mut by_compilation) = db
        .source_paths()
        .map(|p| {
            (
                p.by_module(db).clone(),
                p.default(db).clone(),
                p.by_compilation(db).clone(),
            )
        })
        .unwrap_or_default();
    if !replaced_modules.is_empty() {
        by_compilation
            .retain(|c: &vlie_salsa::CompilationId, _| !replaced_modules.contains(&c.module));
    }
    by_module.extend(source_path_roots.by_module);
    by_compilation.extend(source_path_roots.by_compilation);
    let source_paths = vlie_salsa::SourcePaths::builder(by_module, default_entries, on_source_path)
        .by_compilation(by_compilation)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_source_paths(source_paths);

    db.set_availability(vlie_salsa::AvailabilityLevel::FullyParsed);
}
