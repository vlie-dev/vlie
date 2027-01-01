// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scan and install the dependency archive pool.

use super::*;

/// Detect the JDK and Kotlin stdlib, and load project dependency JARs, then
/// register them as the Salsa [`ClasspathInput`] so that `workspace_type_index`
/// can include bytecode types.
///
/// Safe to call even when no JDK/stdlib is found (classpath will contain only dep
/// JARs) or when `.vlie/project.json` is absent (classpath will contain only the
/// JDK/stdlib). Sets availability to [`vlie_salsa::AvailabilityLevel::FullSemantic`],
/// and returns each warning the scan raised: a toolchain JDK whose platform it
/// couldn't read (REQ-9471), or a dependency archive it couldn't resolve.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn bootstrap_classpath(db: &mut VlieDatabase, workspace_root: &Path) -> Vec<ClasspathWarning> {
    bootstrap_classpath_roots(db, std::slice::from_ref(&workspace_root.to_path_buf()))
}

/// [`bootstrap_classpath`] for a workspace of several roots: one classpath
/// holding the JDK, the Kotlin stdlib and every root's dependency JARs,
/// each JAR once, in root order.
///
/// The classpath is one input for the whole database, so indexing roots one
/// at a time would leave only the last root's dependencies on it.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn bootstrap_classpath_roots(
    db: &mut VlieDatabase,
    workspace_roots: &[PathBuf],
) -> Vec<ClasspathWarning> {
    apply_classpath(db, scan_classpath(workspace_roots))
}

/// The classpath scanning the workspace roots found, each archive hashed,
/// before it becomes the database's input, together with the library-cache
/// lease opened for the scan. Hashing every archive is the costly part, so
/// the language server scans on a background job (ADR-0457).
#[must_use = "pass to apply_classpath and report every ClasspathWarning (REQ-8661)"]
pub struct ClasspathScan(
    Vec<JarEntry>,
    Vec<ClasspathWarning>,
    Option<vlie_library_index::LibraryCacheLease>,
);

impl ClasspathScan {
    /// Scan result for an empty classpath.
    pub fn empty() -> Self {
        Self(Vec::new(), Vec::new(), None)
    }

    /// The archives in classpath order.
    pub fn jars(&self) -> &[JarEntry] {
        &self.0
    }

    /// The warnings captured while scanning.
    pub fn warnings(&self) -> &[ClasspathWarning] {
        &self.1
    }

    /// Consume the scan to inspect its warnings.
    pub fn into_warnings(self) -> Vec<ClasspathWarning> {
        self.1
    }

    /// Consume the scan to inspect its archives.
    pub fn into_jars(self) -> Vec<JarEntry> {
        self.0
    }

    /// The scan of `jars`, with the library caches brought in line with
    /// them: the shared cache records the content each path holds and drops
    /// replaced content no path holds any more, and each root's project
    /// cache keeps only the scanned content (REQ-1155). This waits for the
    /// caches' cross-process write lock, so it runs where the scan runs,
    /// never on a thread that answers requests (REQ-6049). A confined worker
    /// holds no caches, so it has none to bring in line.
    pub fn reconciled(
        jars: Vec<JarEntry>,
        warnings: Vec<ClasspathWarning>,
        workspace_roots: &[PathBuf],
        shared_cache_dir: &Path,
        library_cache: Option<vlie_library_index::LibraryCacheLease>,
    ) -> Self {
        if vlie_runtime::filesystem::is_confined() {
            return Self(jars, warnings, library_cache);
        }
        if let Err(error) = vlie_library_index::record_archives(shared_cache_dir, &jars) {
            tracing::warn!(%error, "shared classpath cache unavailable");
        }
        let valid: Vec<_> = jars.iter().map(|j| j.hash).collect();
        for root in workspace_roots {
            if let Err(error) = vlie_library_index::invalidate_stale_cache(
                &vlie_library_index::default_cache_dir(Some(root)),
                &valid,
            ) {
                tracing::warn!(%error, "project classpath cache unavailable");
            }
        }
        Self(jars, warnings, library_cache)
    }
}

/// Set the scanned classpath as the one [`ClasspathInput`], transfer the
/// scan's library-cache lease to `db`, and return each warning the scan
/// raised, for the caller to report where its user reads warnings.
#[must_use = "report every ClasspathWarning where the user reads warnings (REQ-8661)"]
pub fn apply_classpath(db: &mut VlieDatabase, scan: ClasspathScan) -> Vec<ClasspathWarning> {
    let jars_arc: Arc<[JarEntry]> = Arc::from(scan.0);
    let classpath = ClasspathInput::builder(jars_arc)
        .durability(vlie_salsa::Durability::HIGH)
        .new(db);
    db.set_classpath(classpath);
    db.set_library_cache_lease(
        scan.2
            .map(|lease| Arc::new(lease) as Arc<dyn std::any::Any + Send + Sync>),
    );
    db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
    scan.1
}

/// Find the JDK view, the Kotlin stdlib and every root's dependency
/// archives, and hash each, touching no database.
pub fn scan_classpath(workspace_roots: &[PathBuf]) -> ClasspathScan {
    // The library cache opens here, outside every query, and travels with the
    // scan into `apply_classpath` so the database and its snapshots hold the
    // lease while queries read stubs and indexes (REQ-3114).
    let library_cache = vlie_library_index::open_stub_cache();
    let mut jars: Vec<JarEntry> = Vec::new();
    let mut warnings: Vec<ClasspathWarning> = Vec::new();
    let mut seen_toolchains: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen_unresolved: FxHashSet<vlie_sync_core::UnresolvedArchive> = FxHashSet::default();
    // A model that doesn't load gives no classpath; `synced_model` warns of
    // it once, as the load falls back to convention detection.
    let configs: Vec<(&PathBuf, vlie_project_model::ProjectConfig)> = workspace_roots
        .iter()
        .filter_map(|root| Some((root, vlie_project_model::load_project_config(root).ok()??)))
        .collect();
    // The classpath is one input, so it holds one default JDK view across
    // all modeled roots: the highest `--release` when every Java compilation
    // across every root is release-filtered, else the runtime image.
    let mut platform_cache = PlatformCache::default();
    let release = jdk_view_release_across(
        configs.iter().map(|(_, config)| config),
        &mut platform_cache,
    );

    // JDK: its `ct.sym` view at the release every Java module compiles with,
    // as `javac --release` reads it, else the runtime image (jimage or rt.jar).
    if let Some((path, view_release)) = platform_view(release) {
        let companions = vlie_binary_archives::jdk_boot_companion_jars(&path);
        let hash = compute_file_hash(&path);
        jars.push(match view_release {
            Some(release) => JarEntry::at_release(path, hash, release),
            None => JarEntry::new(path, hash),
        });
        for companion in companions {
            push_jdk_companion(&mut jars, companion);
        }
    }
    // `ct.sym` at each other release a compilation's `--release` names, and
    // the runtime image of each other JDK a compilation's toolchain compiles
    // against, each of which only its compilations read (REQ-9985,
    // ADR-0571, ADR-0645).
    let host = platform_cache.host_compiler();
    let host_platform =
        platform_view(None).map(|(path, release)| vlie_salsa::PlatformArchive { path, release });
    let mut releases: FxHashMap<PathBuf, BTreeSet<u16>> = FxHashMap::default();
    let mut patches = Vec::new();
    for (root, config) in &configs {
        vlie_runtime::cancellation::checkpoint();
        for module in &config.modules {
            let module_dir = root.join(module.path.as_deref().unwrap_or(""));
            let mut module_archives_cache: Option<Vec<PathBuf>> = None;
            let module_javac = module
                .compiler
                .as_ref()
                .map(|c| vlie_salsa::JavacOptions::parse(&c.java_compiler_args));
            let module_kotlin_jdk = module.compiler.as_ref().and_then(|c| {
                vlie_salsa::KotlincOptions::parse(&c.kotlin_compiler_args).jdk_release
            });
            for compilation in module.effective_compilations() {
                let own_javac = compilation
                    .java_compiler_args
                    .as_ref()
                    .map(|args| vlie_salsa::JavacOptions::parse(args));
                let options = own_javac.as_ref().or(module_javac.as_ref());
                let preview = options.is_some_and(|o| o.enable_preview);
                let view = jar_release(module, &compilation, host, &mut platform_cache);
                let mp_archives = options
                    .filter(|o| !o.module_path.is_empty())
                    .map(|o| {
                        let module_archives = module_archives_cache
                            .get_or_insert_with(|| module.module_archives(config));
                        module_path_archives(module_archives, &o.module_path)
                    })
                    .unwrap_or_default();
                for path in module
                    .compilation_archives(config, &compilation)
                    .into_iter()
                    .chain(mp_archives)
                {
                    releases.entry(path).or_default().insert(view);
                }
                if let Some(options) = options {
                    for patch in patch_archives(options, &module_dir) {
                        releases.entry(patch.path.clone()).or_default().insert(view);
                        patches.push(patch.path);
                    }
                }
                let (java_platform, java_unreadable) = java_compilation_platform(
                    module,
                    &compilation,
                    preview,
                    host,
                    host_platform.as_ref(),
                    &mut platform_cache,
                );
                if let Some(warning) = java_unreadable
                    && seen_toolchains.insert(warning.home.clone())
                {
                    warnings.push(ClasspathWarning::UnreadableToolchain(warning));
                }
                if let Some(platform) = java_platform {
                    push_platform_archive(&mut jars, platform);
                }
                let kotlin_jdk_release = match compilation.kotlin_compiler_args.as_ref() {
                    Some(args) => vlie_salsa::KotlincOptions::parse(args).jdk_release,
                    None => module_kotlin_jdk,
                };
                let (kotlin_platform, kotlin_unreadable) = kotlin_compilation_platform(
                    module,
                    &compilation,
                    kotlin_jdk_release,
                    host_platform.as_ref(),
                    &mut platform_cache,
                );
                if let Some(warning) = kotlin_unreadable
                    && seen_toolchains.insert(warning.home.clone())
                {
                    warnings.push(ClasspathWarning::UnreadableToolchain(warning));
                }
                if let Some(platform) = kotlin_platform {
                    push_platform_archive(&mut jars, platform);
                }
            }
        }
    }

    // One pool entry per physical dependency, except for JEP 238 archives
    // whose class entries depend on the referencing compilation's release.
    let mut listed: FxHashSet<PathBuf> = jars.iter().map(|jar| jar.path.clone()).collect();
    let mut add_archive =
        |path: PathBuf, hash, sources: Option<PathBuf>, file: Option<std::fs::File>| {
            // A composite metadata archive is read one source set at a time,
            // each its own entry, as the compilations that read it choose.
            let composite = file
                .as_ref()
                .and_then(|file| file.try_clone().ok())
                .and_then(|file| vlie_binary_archives::CompositeArchive::from_file(&path, file));
            if let Some(composite) = composite {
                for source_set in composite.source_sets {
                    jars.push(
                        JarEntry::source_set_of(path.clone(), hash, source_set)
                            .with_sources(sources.clone()),
                    );
                }
            } else if file.is_some_and(vlie_binary_archives::is_multi_release_jar_file) {
                let views = releases
                    .remove(&path)
                    .unwrap_or_else(|| BTreeSet::from([u16::from(host.0)]));
                for release in views {
                    jars.push(
                        JarEntry::at_release(path.clone(), hash, release)
                            .with_sources(sources.clone()),
                    );
                }
            } else {
                jars.push(JarEntry::new(path, hash).with_sources(sources));
            }
        };
    // The fallback Kotlin stdlib can itself be a multi-release dependency.
    if let Some(path) = vlie_binary_archives::detect_kotlin_stdlib()
        && listed.insert(path.clone())
    {
        // The detected fallback is a daemon-side library, independent of
        // the request's model and grants.
        let hash = compute_file_hash(&path);
        let file = vlie_binary_archives::open_kotlin_stdlib(&path);
        add_archive(path, hash, None, file);
    }
    for (_, config) in &configs {
        vlie_runtime::cancellation::checkpoint();
        let resolved = vlie_sync_core::resolve_classpath(config);
        for unresolved in resolved.unresolved {
            if !seen_unresolved.contains(&unresolved) {
                seen_unresolved.insert(unresolved.clone());
                warnings.push(ClasspathWarning::UnresolvedArchive(unresolved));
            }
        }
        for jar in resolved.jars {
            if listed.insert(jar.path.clone()) {
                let file = match open_resolved_archive(&jar.path) {
                    Ok(file) => file,
                    Err(unresolved) => {
                        if seen_unresolved.insert(unresolved.clone()) {
                            warnings.push(ClasspathWarning::UnresolvedArchive(unresolved));
                        }
                        continue;
                    }
                };
                add_archive(jar.path, jar.hash, jar.source_path, file);
            }
        }
    }
    for patch in patches {
        if listed.insert(patch.clone())
            && let Some(hash) = compute_authorized_file_hash(&patch)
            && let Ok(file) = vlie_runtime::filesystem::open_read(&patch)
        {
            add_archive(patch, hash, None, Some(file));
        }
    }
    ClasspathScan::reconciled(
        jars,
        warnings,
        workspace_roots,
        &vlie_library_index::default_cache_dir(None),
        library_cache,
    )
}

/// Open a resolved dependency through the scope. A class directory has no
/// archive file to inspect; an unreadable path becomes a classpath warning.
pub fn open_resolved_archive(
    path: &Path,
) -> Result<Option<std::fs::File>, vlie_sync_core::UnresolvedArchive> {
    match vlie_runtime::filesystem::open_read(path) {
        Ok(file) => Ok(Some(file)),
        Err(_)
            if vlie_runtime::filesystem::read_metadata(path)
                .is_ok_and(|metadata| metadata.is_dir()) =>
        {
            Ok(None)
        }
        Err(error) => Err(vlie_sync_core::UnresolvedArchive::Unreadable {
            path: path.to_path_buf(),
            reason: error.to_string(),
        }),
    }
}
