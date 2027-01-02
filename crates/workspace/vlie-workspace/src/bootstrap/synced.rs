// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve modules and compilations from a validated project model.

use super::*;

/// Modules from an already-synced project model (`.vlie/project.json`,
/// written by `vlie sync` or the check-corpus tooling), when one exists —
/// the build tool's own resolved source sets, correct even for a
/// non-standard layout (custom Gradle `sourceSets`, per-module Java-release
/// variants like `src/main/java21`, generated-code directories, ...) that
/// the directory-existence convention heuristic below has no way to see.
/// `SourceRootConfig::path` is relative to the synced project's own root
/// (the Gradle init script relativizes against `rootProject.projectDir`),
/// unlike `ConventionModule::source_roots`'s already-absolute paths, so
/// this is the one place in this file that joins against `workspace_root`.
/// `None` when the synced model names no source roots in any module (falls
/// through to convention detection).
pub(super) fn synced_modules(
    workspace_root: &Path,
    config: &vlie_project_model::ProjectConfig,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Option<Vec<ModuleRoots>> {
    let descriptor_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let mut platform_cache = PlatformCache::default();
    let mut archive_cache = ArchiveMetadataCache::default();
    let host = platform_cache.host_compiler();
    let synced_build = matches!(
        config.build_system.as_deref(),
        Some("maven" | "gradle" | "bazel")
    );
    let host_platform =
        platform_view(None).map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
    let incomplete_compilations = config.incomplete_compilations();
    let failed_nested_builds = config.failed_nested_build_paths();
    let under_failed_nested = |path: &str| {
        failed_nested_builds
            .iter()
            .any(|failed| vlie_project_model::ProjectConfig::path_is_within(path, failed))
    };
    let mut composites = crate::kmp_metadata::CompositeArchives::default();
    let modules: Vec<ModuleRoots> = config
        .modules
        .iter()
        .filter_map(|m| {
            if m.source_roots.is_empty() {
                return None;
            }
            let module_incomplete = !m.unresolved_dependencies.is_empty()
                || m.path.as_deref().is_some_and(&under_failed_nested);
            let mut seen = FxHashSet::default();
            // Skip `kind: "resource"`/`"test-resource"` entries (no
            // `language`) — the Gradle init script reports a source set's
            // resource directories alongside its real Java/Kotlin ones (see
            // `bundled_gradle_init_script`), but a resource directory is not
            // source to analyze. Walking one anyway would index any `.java`
            // file placed there (e.g. a real-world sample fixture another
            // module's test suite parses as literal input) as if it were
            // real project code — see `resolve_convention_modules`'s
            // matching filter for the concrete case this fixed.
            // ADR-0437: a root is walked once for each compilation that
            // lists it, so a root several compilations share gives its files
            // one view per compilation after the first.
            let mut derived = m.effective_compilations();
            // The owning source set is the canonical file. Other views inherit
            // its roots even when the language versions happen to agree.
            let sets: BTreeMap<_, _> = derived
                .iter()
                .map(|c| {
                    (
                        c.name.clone(),
                        (c.source_roots.clone(), c.kmp_depends_on.clone()),
                    )
                })
                .collect();
            for c in &mut derived {
                let mut pending = c.kmp_depends_on.clone();
                let mut seen = FxHashSet::default();
                while let Some(parent) = pending.pop() {
                    if seen.insert(parent.clone())
                        && let Some((paths, parents)) = sets.get(&parent)
                    {
                        pending.extend(parents.iter().cloned());
                        for path in paths {
                            if !c.source_roots.contains(path) {
                                c.source_roots.push(path.clone());
                            }
                        }
                    }
                }
            }
            let module_dir =
                vlie_core::join_path(workspace_root, Path::new(m.path.as_deref().unwrap_or("")));
            let module_args = m
                .compiler
                .as_ref()
                .map_or(&[][..], |c| &c.java_compiler_args);
            let module_javac_raw = parse_javac(module_args, &module_dir);
            let comp_javac_raw: Vec<Option<vlie_salsa::JavacOptions>> = derived
                .iter()
                .map(|c| {
                    c.java_compiler_args
                        .as_deref()
                        .map(|args| parse_javac(args, &module_dir))
                })
                .collect();
            let comp_index: FxHashMap<&str, usize> = derived
                .iter()
                .enumerate()
                .map(|(i, c)| (c.name.as_str(), i))
                .collect();
            let mut roots: Vec<ModuleRoot> = Vec::new();
            for r in m.source_roots.iter().filter(|r| r.language.is_some()) {
                let path = vlie_core::join_path(workspace_root, Path::new(&r.path));
                let mut listing = derived
                    .iter()
                    .filter(|c| c.source_roots.contains(&r.path))
                    .collect::<Vec<_>>();
                listing.sort_by_key(|c| !sets[&c.name].0.contains(&r.path));
                let mut listing = listing.into_iter().peekable();
                if listing.peek().is_none() {
                    if seen.insert((path.clone(), None)) {
                        let mut root = ModuleRoot::new(path, None);
                        root.generated = r.generated;
                        root.filter = SourceFilter::excluding(&r.excludes);
                        root.classpath_incomplete =
                            module_incomplete || under_failed_nested(&r.path);
                        roots.push(root);
                    }
                    continue;
                }
                for c in listing {
                    if seen.insert((path.clone(), Some(smol_str::SmolStr::new(&c.name)))) {
                        let mut root = ModuleRoot::new(path.clone(), Some(&c.name));
                        root.generated = r.generated;
                        root.filter = c.filter_for(r);
                        root.classpath_incomplete = module_incomplete
                            || incomplete_compilations.contains(&(m.id.clone(), c.name.clone()));
                        root.java = c
                            .java_release
                            .map(|r| (vlie_core::JavaVersion(r), true))
                            .or(c.java_source.map(|s| (vlie_core::JavaVersion(s), false)));
                        root.java_preview = comp_index
                            .get(c.name.as_str())
                            .and_then(|&i| comp_javac_raw[i].as_ref())
                            .map(|opts| opts.enable_preview);
                        // The build's toolchain javac compiles it, whatever
                        // `--release` it reads the platform at.
                        root.java_compiler = c
                            .java_home
                            .as_deref()
                            .and_then(|home| platform_cache.toolchain_compiler(home));
                        roots.push(root);
                    }
                }
            }
            let mut module_archives_cache: Option<Vec<PathBuf>> = None;
            let coordinates = Arc::new(
                m.dependency_refs
                    .iter()
                    .filter_map(|r| config.jar_pool.get(r.index))
                    .chain(&m.dependencies)
                    .filter_map(|dep| {
                        Some((
                            PathBuf::from(&dep.path),
                            vlie_salsa::MavenCoordinates {
                                gav: dep.maven_coordinates()?.into(),
                                classifier: dep.classifier.as_deref().map(smol_str::SmolStr::new),
                            },
                        ))
                    })
                    .collect::<BTreeMap<_, _>>(),
            );
            let compilations: BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation> = derived
                .iter()
                .enumerate()
                .map(|(idx, c)| {
                    let options = comp_javac_raw[idx]
                        .as_ref()
                        .or_else(|| m.compiler.as_ref().map(|_| &module_javac_raw));
                    let module_path = options
                        .map(|o| o.module_path.as_slice())
                        .unwrap_or_default();
                    let patches: Arc<[vlie_salsa::PatchArchive]> = options
                        .map(|o| patch_archives(o, &module_dir))
                        .unwrap_or_default()
                        .into();
                    let mut archives = if module_path.is_empty() {
                        Vec::new()
                    } else {
                        let module_archives =
                            module_archives_cache.get_or_insert_with(|| m.module_archives(config));
                        module_path_archives(module_archives, module_path)
                    };
                    let mut seen_archives: FxHashSet<PathBuf> = archives.iter().cloned().collect();
                    for archive in m.compilation_archives(config, c) {
                        if seen_archives.insert(archive.clone()) {
                            archives.push(archive);
                        }
                    }
                    archives.extend(m.unanalyzed_outputs(config, c));
                    let compiler = m.compiler.as_ref();
                    let kotlinc = c
                        .kotlin_compiler_args
                        .as_ref()
                        .or_else(|| compiler.map(|o| &o.kotlin_compiler_args))
                        .map(|args| {
                            let mut options = vlie_salsa::KotlincOptions::parse(args);
                            if let Some(base) = compiler {
                                options.compiler_version = base
                                    .kotlin_version
                                    .as_deref()
                                    .and_then(vlie_core::KotlinCompilerVersion::of_release);
                                for id in &base.kotlin_plugin_ids {
                                    options.activate_plugin(id);
                                }
                                options.language_version = options.language_version.or_else(|| {
                                    base.kotlin_language_version
                                        .as_deref()
                                        .or(base.kotlin_version.as_deref())
                                        .and_then(vlie_core::KotlinVersion::of_release)
                                });
                                options.api_version = options.api_version.or_else(|| {
                                    base.kotlin_api_version
                                        .as_deref()
                                        .and_then(vlie_core::KotlinVersion::of_release)
                                });
                            }
                            Arc::new(options)
                        });
                    let preview = options.is_some_and(|o| o.enable_preview);
                    let platform = java_compilation_platform(
                        m,
                        c,
                        preview,
                        host,
                        host_platform.as_ref(),
                        &mut platform_cache,
                    )
                    .0;
                    let kotlin_platform = kotlin_compilation_platform(
                        m,
                        c,
                        kotlinc.as_deref().and_then(|o| o.jdk_release),
                        host_platform.as_ref(),
                        &mut platform_cache,
                    )
                    .0
                    .filter(|kp| Some(kp) != platform.as_ref());
                    if let Some(ref plat) = platform {
                        archives = after_boot_companions(
                            vlie_binary_archives::jdk_boot_companion_jars(&plat.path),
                            archives,
                        );
                    }
                    if let Some(ref plat) = kotlin_platform {
                        archives = after_boot_companions(
                            vlie_binary_archives::jdk_boot_companion_jars(&plat.path),
                            archives,
                        );
                    }
                    let kmp_source_sets = Arc::new(crate::kmp_metadata::kmp_source_sets(
                        config,
                        m,
                        &derived,
                        c,
                        &archives,
                        &mut composites,
                    ));
                    let archives: Arc<[PathBuf]> = archives.into();
                    let local = |name: &String| vlie_salsa::CompilationId {
                        module: smol_str::SmolStr::new(&m.id),
                        name: smol_str::SmolStr::new(name),
                    };
                    let depends_on = c
                        .depends_on
                        .iter()
                        .map(|name| vlie_salsa::CompilationId {
                            module: smol_str::SmolStr::new(&m.id),
                            name: smol_str::SmolStr::new(name),
                        })
                        .collect();
                    let explicit_output = options.and_then(|o| o.output_dir.as_deref());
                    let modeled_output = c.java_output.as_deref().map(Path::new);
                    // Bazel resolves its relative arguments against the execroot, not
                    // the build module's directory. The synced path records that root.
                    let output = if config.build_system.as_deref() == Some("bazel")
                        && explicit_output.is_some_and(Path::is_relative)
                    {
                        modeled_output.or(explicit_output)
                    } else {
                        explicit_output.or(modeled_output)
                    };
                    let class_output_dir = output.map(|dir| module_dir.join(dir));
                    let class_output_dir = match class_output_dir {
                        Some(path) => vlie_salsa::ClassOutputDirectory::Present(path),
                        None if config.version >= 4
                            && matches!(
                                config.build_system.as_deref(),
                                Some("maven" | "gradle")
                            ) =>
                        {
                            vlie_salsa::ClassOutputDirectory::Absent
                        }
                        None => vlie_salsa::ClassOutputDirectory::Unknown,
                    };
                    (
                        smol_str::SmolStr::new(&c.name),
                        vlie_salsa::Compilation {
                            archives: Some(archives),
                            kmp_source_sets,
                            target_platform: c.target_platform,
                            friend_compilations: c
                                .friend_compilations
                                .iter()
                                .map(local)
                                .chain(c.friend_module_compilations.iter().map(|friend| {
                                    vlie_salsa::CompilationId {
                                        module: smol_str::SmolStr::new(&friend.module),
                                        name: smol_str::SmolStr::new(&friend.compilation),
                                    }
                                }))
                                .collect(),
                            kmp_depends_on: c.kmp_depends_on.iter().map(local).collect(),
                            coordinates: Arc::clone(&coordinates),
                            kotlinc,
                            depends_on,
                            platform,
                            kotlin_platform,
                            patches,
                            class_output_dir,
                            kotlin_output_dirs: c
                                .other_outputs
                                .iter()
                                .filter(|output| output.compiler == "kotlinc")
                                .map(|output| module_dir.join(&output.path))
                                .collect(),
                        },
                    )
                })
                .collect();
            // javac takes `--system` only from target 9 (`Arguments`), so a
            // compilation at a level below runs on javac's own image.
            let module_level = m
                .compiler
                .as_ref()
                .and_then(|c| c.java_release.or(c.java_source));
            let takes_system = |c: &vlie_project_model::CompilationConfig| {
                c.java_release
                    .or(c.java_source)
                    .or(module_level)
                    .is_none_or(|level| level >= 9)
            };
            let platform_of = |name: &str| {
                compilations
                    .get(name)
                    .and_then(|c: &vlie_salsa::Compilation| c.platform.as_ref())
            };
            let all_take_system = derived.iter().all(&takes_system);
            // Every module of the model is a build module javac compiles
            // with options of its own, none where the model records no
            // arguments, so its compilations keep their own level, compiler
            // and build descriptor.
            let javac = {
                let javac = module_javac_raw.clone();
                Some(Arc::new(if all_take_system {
                    toolchain_system(
                        javac,
                        derived.iter().map(|c| platform_of(&c.name)),
                        host_platform.as_ref(),
                    )
                } else {
                    javac
                }))
            };
            // ADR-0615: a compilation whose compile task the model records
            // arguments of its own for compiles with them, on its own
            // toolchain's `--system` as the module's options take theirs.
            // ADR-0678: a Gradle compilation of a named module takes the
            // module path Gradle infers, and REQ-6966: a compilation's
            // options name the manifest class path entries javac doesn't
            // find; either needs options of the compilation's own.
            let gradle = config.build_system.as_deref() == Some("gradle");
            let maven = config.build_system.as_deref() == Some("maven");
            let compilation_javac: BTreeMap<smol_str::SmolStr, Arc<vlie_salsa::JavacOptions>> =
                derived
                    .iter()
                    .zip(comp_javac_raw)
                    .filter_map(|(c, own_javac)| {
                        let class_path = m.compilation_archives(config, c);
                        let modular = (gradle || maven)
                            && c.source_roots.iter().any(|r| {
                                overlay_file_exists(
                                    &vlie_core::join_path(workspace_root, Path::new(r))
                                        .join("module-info.java"),
                                    overlay,
                                )
                            });
                        let selected = module_javac_raw.for_build_compilation(
                            own_javac,
                            config.build_system.as_deref(),
                            modular,
                            &class_path,
                            |entry| archive_cache.declares_module(entry),
                        );
                        let mut own_options = selected.is_some();
                        let mut javac = selected.unwrap_or_else(|| module_javac_raw.clone());
                        let class_path: Vec<PathBuf> = if javac.module_path.is_empty() {
                            class_path
                        } else {
                            let mp: FxHashSet<&Path> =
                                javac.module_path.iter().map(PathBuf::as_path).collect();
                            class_path
                                .into_iter()
                                .filter(|entry| !mp.contains(entry.as_path()))
                                .collect()
                        };
                        let missing = missing_manifest_class_path(&class_path, &mut archive_cache);
                        own_options |= !missing.is_empty();
                        javac.missing_path_elements.extend(missing);
                        if !own_options {
                            return None;
                        }
                        let javac = if takes_system(c) {
                            toolchain_system(javac, [platform_of(&c.name)], host_platform.as_ref())
                        } else {
                            javac
                        };
                        Some((smol_str::SmolStr::new(&c.name), Arc::new(javac)))
                    })
                    .collect();
            // kotlinc's `-language-version` decides the language rules. The
            // compiler release stands in when the build gives none.
            let detected_kotlin = m.compiler.as_ref().and_then(|c| {
                c.kotlin_language_version
                    .as_deref()
                    .and_then(vlie_core::KotlinVersion::of_release)
                    .or_else(|| {
                        vlie_core::KotlinVersion::from_compiler_args(&c.kotlin_compiler_args)
                    })
                    .or_else(|| {
                        c.kotlin_version
                            .as_deref()
                            .and_then(vlie_core::KotlinVersion::of_release)
                    })
            });
            let versions = m
                .compiler
                .as_ref()
                .map(|c| vlie_core::TargetVersions {
                    java: module_level.map(vlie_core::JavaVersion).unwrap_or_default(),
                    kotlin: detected_kotlin.unwrap_or_default(),
                    // REQ-3418: the features the module's kotlinc arguments
                    // turn on or off decide a feature-gated level.
                    kotlin_features: vlie_core::KotlinFeatures::from_compiler_args(
                        &c.kotlin_compiler_args,
                    ),
                    kotlin_compiler: c
                        .kotlin_version
                        .as_deref()
                        .and_then(vlie_core::KotlinCompilerVersion::of_release),
                    // ADR-0392: the build's own `--enable-preview` decides
                    // whether a preview feature is legal in the module.
                    java_preview: javac.as_ref().is_some_and(|j| j.enable_preview),
                    // ADR-0550: `-XDforcePreview` makes every feature a
                    // preview in the module.
                    java_force_preview: javac.as_ref().is_some_and(|j| j.hidden.force_preview),
                    java_release: c.java_release.is_some(),
                    // Each root sets the JDK that compiles it.
                    ..vlie_core::TargetVersions::default()
                })
                .unwrap_or_default();
            let source_path_of = |javac: &vlie_salsa::JavacOptions| -> Option<Vec<PathBuf>> {
                let entries = javac.source_path.as_ref()?;
                Some(entries.iter().map(|e| module_dir.join(e)).collect())
            };
            let source_path = javac.as_deref().and_then(source_path_of);
            let compilation_source_paths = compilation_javac
                .iter()
                .map(|(name, javac)| (name.clone(), source_path_of(javac)))
                .filter(|(_, own)| *own != source_path)
                .collect();
            let compilation_deps: BTreeMap<smol_str::SmolStr, Vec<vlie_salsa::CompilationId>> =
                derived
                    .iter()
                    .map(|c| {
                        let mut deps: Vec<vlie_salsa::CompilationId> = c
                            .depends_on
                            .iter()
                            .map(|name| vlie_salsa::CompilationId {
                                module: smol_str::SmolStr::new(&m.id),
                                name: smol_str::SmolStr::new(name),
                            })
                            .collect();
                        let mut seen_deps: FxHashSet<vlie_salsa::CompilationId> =
                            deps.iter().cloned().collect();
                        for item in &c.classpath {
                            if let vlie_project_model::ClasspathItem::Compilation {
                                module,
                                compilation,
                            } = item
                            {
                                let dep = vlie_salsa::CompilationId {
                                    module: smol_str::SmolStr::new(module),
                                    name: smol_str::SmolStr::new(compilation),
                                };
                                if seen_deps.insert(dep.clone()) {
                                    deps.push(dep);
                                }
                            }
                        }
                        for d in &m.module_deps {
                            if c.scopes.iter().any(|s| s == &d.scope) {
                                let dep = vlie_salsa::CompilationId {
                                    module: smol_str::SmolStr::new(&d.id),
                                    name: smol_str::SmolStr::new(
                                        d.compilation.as_deref().unwrap_or("main"),
                                    ),
                                };
                                if seen_deps.insert(dep.clone()) {
                                    deps.push(dep);
                                }
                            }
                        }
                        (smol_str::SmolStr::new(&c.name), deps)
                    })
                    .collect();
            // A compilation sees another module's compilation only by an
            // edge of its own, so `main` never sees what only `test` reads.
            let mut compilations = compilations;
            let own: FxHashSet<smol_str::SmolStr> = compilations.keys().cloned().collect();
            for (name, deps) in &compilation_deps {
                if let Some(compilation) = compilations.get_mut(name) {
                    let mut existing: FxHashSet<vlie_salsa::CompilationId> =
                        compilation.depends_on.iter().cloned().collect();
                    // A dependency on the module's own project is its `main`
                    // (or the named compilation) unless that is this one.
                    let reads = |dep: &&vlie_salsa::CompilationId| {
                        dep.module != m.id.as_str()
                            || (dep.name != *name && own.contains(&dep.name))
                    };
                    for dep in deps.iter().filter(reads) {
                        if existing.insert(dep.clone()) {
                            compilation.depends_on.push(dep.clone());
                        }
                    }
                }
            }
            Some(ModuleRoots {
                classpath_incomplete: module_incomplete,
                id: Some(smol_str::SmolStr::new(&m.id)),
                source_path,
                compilation_source_paths,
                roots,
                versions,
                version_detected: module_level.is_some() || detected_kotlin.is_some(),
                deps: config.module_deps_complete().then(|| {
                    let mut deps: Vec<smol_str::SmolStr> = m
                        .module_deps
                        .iter()
                        .map(|d| smol_str::SmolStr::new(&d.id))
                        .collect();
                    let mut seen_mod_deps: FxHashSet<smol_str::SmolStr> =
                        deps.iter().cloned().collect();
                    // Compilations (e.g., Gradle `internalClusterTest`) can
                    // depend on another module's compilation via
                    // `ClasspathItem::Compilation` without that module
                    // appearing in `m.module_deps`; include those modules so
                    // module-level visibility matches compilation-level edges.
                    for comp_deps in compilation_deps.values() {
                        for dep in comp_deps {
                            if dep.module != m.id.as_str()
                                && seen_mod_deps.insert(dep.module.clone())
                            {
                                deps.push(dep.module.clone());
                            }
                        }
                    }
                    deps
                }),
                compilation_deps,
                compilations,
                jar_releases: derived
                    .iter()
                    .map(|c| {
                        (
                            c.name.as_str().into(),
                            jar_release(m, c, host, &mut platform_cache),
                        )
                    })
                    .collect(),
                unpinned: derived
                    .iter()
                    .filter(|c| synced_build && c.java_home.is_none())
                    .map(|c| c.name.as_str().into())
                    .collect(),
                unpinned_module: synced_build && derived.is_empty(),
                tests: derived
                    .iter()
                    .filter(|c| c.compiles_tests())
                    .map(|c| smol_str::SmolStr::new(&c.name))
                    .collect(),
                java_module: m.java_module.clone(),
                declared_java_module: m
                    .declared_java_module
                    .as_deref()
                    .map(smol_str::SmolStr::new),
                javac,
                compilation_javac,
                descriptor: Some(config.descriptor_of(&descriptor_root, m)),
            })
        })
        .collect();
    (!modules.is_empty()).then_some(modules)
}
