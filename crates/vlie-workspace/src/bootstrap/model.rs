// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolved module roots, source versions, and model union.

use super::*;

/// A module's source roots paired with its detected target versions.
///
/// Different modules in a multi-module Gradle/Maven workspace can declare
/// different `sourceCompatibility`/`jvmTarget` values — see
/// `project/specs/SPC-0180-target-language-versions.md` for how per-module
/// detection results turn into per-file [`LanguageVersions`] overrides.
#[derive(Clone)]
pub(crate) struct ModuleRoots {
    /// Build-tool identity of the module (`:byte-buddy-dep`, a Maven module
    /// path, or a convention-detected module directory), recorded per file as
    /// [`vlie_salsa::ModuleAssignments`] so a check that reasons about a
    /// *compilation* rather than the whole workspace has something to ask.
    /// `None` for the workspace-root catch-all, which is not a real module.
    pub(crate) id: Option<smol_str::SmolStr>,
    pub(crate) roots: Vec<ModuleRoot>,
    /// Whether this module lacks a build-resolved classpath.
    pub(crate) classpath_incomplete: bool,
    pub(crate) versions: TargetVersions,
    /// Whether a build declared a language version, even if it equals the default.
    pub(crate) version_detected: bool,
    /// The modules this one is compiled against, when the project model
    /// states every edge (ADR-0387); `None` leaves the module seeing every
    /// module's types.
    pub(crate) deps: Option<Vec<smol_str::SmolStr>>,
    /// The compilations each of this module's compilations compiles against
    /// when the project model states every edge, scoped to each compilation's
    /// own classpath / dependency scopes (never mixing `test` or `archTest`
    /// edges into `main`).
    pub(crate) compilation_deps: BTreeMap<smol_str::SmolStr, Vec<vlie_salsa::CompilationId>>,
    /// The module's compilations by name (ADR-0437).
    pub(crate) compilations: BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation>,
    /// The JEP 238 dependency view selected by each compilation.
    pub(crate) jar_releases: BTreeMap<smol_str::SmolStr, u16>,
    /// Maven or Gradle compilations with no compiler home in the model.
    pub(crate) unpinned: BTreeSet<smol_str::SmolStr>,
    /// The equivalent for a build module with no compilation records.
    pub(crate) unpinned_module: bool,
    /// The names of the compilations that compile its tests.
    pub(crate) tests: BTreeSet<smol_str::SmolStr>,
    /// Where javac's module system places the module's Java sources, when
    /// the project model records a module source path or a patch.
    pub(crate) java_module: Option<vlie_project::JavaModulePlacement>,
    /// Plugin-declared JPMS module name exposed to dependent sibling modules
    /// when the module's compiled sources contain no `module-info.java`.
    pub(crate) declared_java_module: Option<smol_str::SmolStr>,
    /// The javac options the project model's javac arguments state for the
    /// module (ADR-0535), `None` when no model states them.
    pub(crate) javac: Option<Arc<vlie_salsa::JavacOptions>>,
    /// The javac options of each compilation the project model gives
    /// arguments of its own (ADR-0615).
    pub(crate) compilation_javac: BTreeMap<smol_str::SmolStr, Arc<vlie_salsa::JavacOptions>>,
    /// The build file that states the module's options, where a
    /// compilation-level diagnostic of the module is shown (ADR-0545);
    /// `None` for a module no project model states.
    pub(crate) descriptor: Option<PathBuf>,
    /// The module's source path, the `-sourcepath` of its javac arguments
    /// with each entry resolved against the module's directory, `None` when
    /// the arguments give none (ADR-0570).
    pub(crate) source_path: Option<Vec<PathBuf>>,
    /// The source path of each compilation whose own javac arguments give it
    /// another than `source_path`, `None` when they give it none.
    pub(crate) compilation_source_paths: BTreeMap<smol_str::SmolStr, Option<Vec<PathBuf>>>,
}

impl ModuleRoots {
    /// Each directory javac reads a source of this module from on demand:
    /// the module's source path, then its compilations' own, each once.
    pub(crate) fn source_path_entries(&self) -> Vec<&PathBuf> {
        let mut entries: Vec<&PathBuf> = Vec::new();
        for entry in self
            .source_path
            .iter()
            .chain(self.compilation_source_paths.values().flatten())
            .flatten()
        {
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        entries
    }
}

/// The source paths of a scanned workspace as logical paths (ADR-0570).
#[derive(Default)]
pub(crate) struct SourcePathRoots {
    /// Each module's, where its javac arguments give one.
    pub(crate) by_module: BTreeMap<smol_str::SmolStr, Vec<smol_str::SmolStr>>,
    /// That of each compilation given another than its module's.
    pub(crate) by_compilation: BTreeMap<vlie_salsa::CompilationId, Option<Vec<smol_str::SmolStr>>>,
}

impl SourcePathRoots {
    /// Whether no module and no compilation has a source path of its own.
    pub(crate) fn is_empty(&self) -> bool {
        self.by_module.is_empty() && self.by_compilation.is_empty()
    }

    /// Renames each module `remap` holds to the ID it's installed under.
    pub(super) fn qualify(&mut self, remap: &FxHashMap<smol_str::SmolStr, smol_str::SmolStr>) {
        for (raw, qualified) in remap {
            if let Some(entries) = self.by_module.remove(raw) {
                self.by_module.insert(qualified.clone(), entries);
            }
        }
        self.by_compilation = std::mem::take(&mut self.by_compilation)
            .into_iter()
            .map(|(mut compilation, entries)| {
                if let Some(qualified) = remap.get(&compilation.module) {
                    compilation.module = qualified.clone();
                }
                (compilation, entries)
            })
            .collect();
    }
}

/// The placement of a file under `root`, a source root of a module the
/// project model places as `java_module`.
pub(super) fn file_placement(
    java_module: &vlie_project::JavaModulePlacement,
    root: &Path,
) -> vlie_salsa::ModulePlacement {
    match java_module {
        vlie_project::JavaModulePlacement::SourcePath { name } => {
            // The root is compared with files' logical paths, which come from
            // their canonical paths.
            let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            vlie_salsa::ModulePlacement::SourcePath {
                name: smol_str::SmolStr::new(name),
                root: vlie_common::logical_path(&canonical),
            }
        }
        vlie_project::JavaModulePlacement::Patch { name } => vlie_salsa::ModulePlacement::Patch {
            name: smol_str::SmolStr::new(name),
        },
    }
}

/// One source root of a module, and the compilation that compiles it.
#[derive(Clone)]
pub(crate) struct ModuleRoot {
    pub(crate) path: PathBuf,
    pub(crate) generated: bool,
    /// The compilation's name within the module, or `None` for the
    /// catch-all, whose files have no compilation.
    pub(crate) compilation: Option<smol_str::SmolStr>,
    /// The Java level the compilation targets where the model names one
    /// per compilation, as a test source set compiled at a later release
    /// has, and whether it is a `--release`.
    pub(crate) java: Option<(vlie_common::JavaVersion, bool)>,
    /// Whether the compilation's own compiler arguments enable preview,
    /// where the model records them per compilation.
    pub(crate) java_preview: Option<bool>,
    /// The feature version of the toolchain JDK whose javac compiles the
    /// compilation, where the model names one (REQ-9472).
    pub(crate) java_compiler: Option<vlie_common::JavaVersion>,
    /// The files under the root the build's compiler compiles, so the module
    /// doesn't claim the others (REQ-9903).
    pub(crate) filter: vlie_project::sync::SourceFilter,
    /// Whether this root's compilation has an incomplete classpath or missing
    /// generated sources.
    pub(crate) classpath_incomplete: bool,
}

impl ModuleRoot {
    /// A root with the default filter and no explicit language overrides.
    pub(super) fn new(path: PathBuf, compilation: Option<&str>) -> Self {
        Self {
            path,
            generated: false,
            compilation: compilation.map(smol_str::SmolStr::new),
            java: None,
            java_preview: None,
            java_compiler: None,
            filter: vlie_project::sync::SourceFilter::default(),
            classpath_incomplete: false,
        }
    }

    /// Whether the build compiles `path`, a file the walk found under this
    /// root, which names it under `canonical`, the root's canonical path.
    pub(super) fn compiles(&self, canonical: &Path, path: &Path) -> bool {
        self.filter.is_empty()
            || path
                .strip_prefix(canonical)
                .map_or(true, |relative| self.filter.admits(relative))
    }
}

/// The compilations a module with no project model has: `main` and `test`,
/// each seeing the whole classpath, and `test` seeing `main`.
fn convention_compilations(module: &str) -> BTreeMap<smol_str::SmolStr, vlie_salsa::Compilation> {
    let main = vlie_salsa::CompilationId {
        module: smol_str::SmolStr::new(module),
        name: smol_str::SmolStr::new_static("main"),
    };
    BTreeMap::from([
        (
            main.name.clone(),
            vlie_salsa::Compilation {
                archives: None,
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
        (
            smol_str::SmolStr::new_static("test"),
            vlie_salsa::Compilation {
                archives: None,
                friend_compilations: vec![main.clone()],
                depends_on: vec![main],
                platform: None,
                patches: Default::default(),
                ..Default::default()
            },
        ),
    ])
}
/// Target language versions for a file discovered under `root` of `module`.
pub(super) fn root_target_versions(
    module: &ModuleRoots,
    root: &ModuleRoot,
    default: TargetVersions,
) -> Option<TargetVersions> {
    let mut versions = match root.java {
        Some((java, java_release)) => TargetVersions {
            java,
            java_release,
            ..module.versions
        },
        None => module.versions,
    };
    if let Some(preview) = root.java_preview {
        versions.java_preview = preview;
    }
    versions.java_compiler = root.java_compiler.unwrap_or(default.java_compiler);
    // Decide whether the build supplied an override before raising an unpinned
    // compiler to its target. Otherwise an undetected root looks explicit.
    if versions == default
        && !module.version_detected
        && root.java.is_none()
        && root.java_compiler.is_none()
    {
        return None;
    }
    if root.java_compiler.is_none() {
        versions.java_compiler = versions.java_compiler.max(versions.java);
    }
    Some(versions)
}

/// The unpinned compiler and target of a module's source-path files.
pub(super) fn source_path_target_versions(
    module: &ModuleRoots,
    default: TargetVersions,
) -> Option<TargetVersions> {
    let mut versions = TargetVersions {
        java_compiler: default.java_compiler,
        ..module.versions
    };
    if versions == default && !module.version_detected {
        return None;
    }
    versions.java_compiler = versions.java_compiler.max(versions.java);
    Some(versions)
}

/// Module placement (`SourcePath` or `--patch-module`) for `path` under `root`.
pub(super) fn root_module_placement(
    module: &ModuleRoots,
    root: &ModuleRoot,
    root_javac: Option<&Arc<vlie_salsa::JavacOptions>>,
    path: &Path,
    workspace_root: &Path,
) -> Option<vlie_salsa::ModulePlacement> {
    if let Some(java_module) = &module.java_module {
        Some(file_placement(java_module, &root.path))
    } else {
        // ADR-0547: javac compiles a file under a directory of
        // `--patch-module` into that module.
        root_javac
            .and_then(|javac| javac.patched_module(path, workspace_root))
            .map(|name| vlie_salsa::ModulePlacement::Patch { name: name.clone() })
    }
}
/// What reading a workspace root's synced project model gave.
struct SyncedModel {
    /// The model, read from `.vlie/project.json` without running any build
    /// tool (REQ-8722); `None` where no sync wrote one or it doesn't load.
    config: Option<vlie_project::ProjectConfig>,
    /// What the user is told when the model doesn't load, as the load then
    /// falls back to convention detection, when a newer sync wrote it, as
    /// the load then ignores the fields it doesn't know (REQ-1127), or when
    /// it is incomplete (REQ-8661).
    warning: Option<String>,
}

/// The synced project model at `workspace_root`, with the warning reading
/// it gave for the caller to report.
fn synced_model(workspace_root: &Path) -> SyncedModel {
    let reads = vlie_project::sync::PROJECT_CONFIG_VERSION;
    let (config, warning) = match vlie_project::load_project_config(workspace_root) {
        Ok(Some(config)) => {
            let warning = config.from_newer_schema().then(|| {
                format!(
                    "the project model in {} was written by a newer Vlie (schema version {}, \
                     this one reads {reads}); fields this one doesn't know are ignored; \
                     update Vlie or run `vlie sync --resync` with this version",
                    workspace_root.display(),
                    config.version,
                )
            });
            let incomplete = config
                .incomplete_report()
                .map(|report| format!("the synced model is incomplete:\n{report}"));
            let warnings: Vec<String> = warning.into_iter().chain(incomplete).collect();
            let warning = (!warnings.is_empty()).then(|| warnings.join("\n"));
            (Some(config), warning)
        }
        Ok(None) => (None, None),
        Err(error) => (
            None,
            Some(format!(
                "{error}, so source roots come from convention detection; run \
                     `vlie sync --resync` to rebuild it"
            )),
        ),
    };
    SyncedModel { config, warning }
}

/// The synced modules of the model at `workspace_root`, when it loads.
#[cfg(test)]
pub(super) fn resolve_synced_modules(workspace_root: &Path) -> Option<Vec<ModuleRoots>> {
    let config = synced_model(workspace_root).config?;
    synced_modules(workspace_root, &config, None)
}
/// The build descriptor visible before syncing, when the build has one.
fn build_descriptor(root: &Path) -> Option<PathBuf> {
    vlie_project::ProjectConfig::build_descriptor(root, None).or_else(|| {
        let model = root.join(".vlie/project.json");
        model.is_file().then_some(model)
    })
}

/// Modules from convention-based detection (source roots + target versions):
/// a directory-existence heuristic (`src/main/java` exists ⇒ it's a source
/// root) that requires no successful build-tool invocation at all — so it
/// still finds a module a partial or failed sync missed. Empty when no
/// Gradle/Maven build system is found, or detection found one but named no
/// source roots anywhere.
fn resolve_convention_modules(
    conventions: Option<&vlie_project::ConventionModel>,
    unsynced: bool,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> Vec<ModuleRoots> {
    const CONVENTION_SOURCE_DIRS: &[(&str, &str)] = &[
        ("src/main/java", "main"),
        ("src/main/kotlin", "main"),
        ("src/test/java", "test"),
        ("src/test/kotlin", "test"),
    ];
    match conventions {
        Some(model) => model
            .modules
            .iter()
            .filter_map(|m| {
                // `detect_source_roots`'s convention list also reports
                // `src/main/resources`/`src/test/resources` (tagged
                // `Resource`/`TestResource`, `language: None`) alongside real
                // Java/Kotlin roots — kept for callers that want the full
                // module layout, but a resource directory is not source to
                // analyze. `walk_source_files` finds files by extension
                // alone, so an unfiltered resource root gets walked the same
                // as a real one: a `.java` file sitting in
                // `src/test/resources` as literal test-fixture data (a
                // real-world sample another module's test suite parses to
                // exercise the parser, not code meant to compile) gets
                // indexed and analyzed as if it were real project source.
                // Only roots with a detected language are real source.
                let mut roots: Vec<ModuleRoot> = m
                    .source_roots
                    .iter()
                    .filter(|r| r.language.is_some())
                    .map(|r| {
                        let test = r.kind == vlie_project::SourceRootKind::Test;
                        ModuleRoot::new(r.path.clone(), Some(if test { "test" } else { "main" }))
                    })
                    .collect();
                if let Some(overlay) = overlay {
                    let mut existing: FxHashSet<PathBuf> = roots
                        .iter()
                        .map(|root| Vfs::canonical_path(&root.path))
                        .collect();
                    let module_canon = Vfs::canonical_path(&m.path);
                    for &(dir, compilation) in CONVENTION_SOURCE_DIRS {
                        let candidate_canon = vlie_common::join_path(&module_canon, Path::new(dir));
                        if !existing.contains(&candidate_canon)
                            && overlay
                                .files
                                .keys()
                                .any(|path| path.starts_with(&candidate_canon))
                        {
                            existing.insert(candidate_canon);
                            roots.push(ModuleRoot::new(
                                vlie_common::join_path(&m.path, Path::new(dir)),
                                Some(compilation),
                            ));
                        }
                    }
                }
                if roots.is_empty() {
                    return None;
                }
                // A convention module has no build-tool id; its own root
                // directory is the only identity it has, and it is stable
                // and unique across the workspace.
                let id = smol_str::SmolStr::new(m.path.to_string_lossy());
                Some(ModuleRoots {
                    classpath_incomplete: unsynced,
                    compilations: convention_compilations(&id),
                    tests: BTreeSet::from([smol_str::SmolStr::new_static("test")]),
                    id: Some(id),
                    roots,
                    version_detected: m.java_version.is_some() || m.kotlin_version.is_some(),
                    versions: TargetVersions {
                        java: m.java_version.unwrap_or_default(),
                        kotlin: m.kotlin_version.unwrap_or_default(),
                        java_preview: false,
                        java_force_preview: false,
                        // A text scan can't tell `--release` from a source
                        // level, so it restricts no JDK class.
                        java_release: false,
                        // Each file is set to the JDK that compiles it.
                        ..TargetVersions::default()
                    },
                    deps: None,
                    compilation_deps: BTreeMap::new(),
                    java_module: None,
                    declared_java_module: None,
                    javac: None,
                    compilation_javac: BTreeMap::new(),
                    descriptor: build_descriptor(&m.path),
                    jar_releases: BTreeMap::new(),
                    unpinned: BTreeSet::new(),
                    unpinned_module: false,
                    source_path: None,
                    compilation_source_paths: BTreeMap::new(),
                })
            })
            .collect(),
        None => Vec::new(),
    }
}

/// The modules to walk for source files: the synced project model's modules
/// (see `resolve_synced_modules`) first, then convention-detected modules,
/// then an unconditional whole-`workspace_root` catch-all last.
///
/// All three sources are *unioned*, not one preferred over the others
/// wholesale, and the catch-all is not merely a fallback for when the other
/// two find *nothing* — it always runs, because either source can be only
/// *partially* complete without ever looking empty:
///
/// - A sync that only partially resolved (e.g. a large multi-module Maven
///   reactor where most submodules failed dependency resolution and the
///   synced model names only the few that succeeded) still returns a
///   non-empty, real-looking module list.
/// - A build that overrides its source directory to a non-standard path
///   (`<sourceDirectory>` pointing at a bare `guava/src` instead of the
///   conventional `src/main/java`) makes every convention-detected module
///   resolve to zero source roots — silently, not as an error.
///
/// Either case previously produced a module list that looked non-empty (or,
/// pre-union, *was* non-empty) and so never triggered the old
/// only-when-totally-empty fallback, permanently losing real source
/// coverage. `bootstrap_workspace`'s own file-level dedup (first module to
/// discover a given canonical path wins, including for its per-file
/// target-version tag) makes the unconditional catch-all free of precision
/// cost: every file the synced model or convention detection already found
/// keeps that source's more accurate target-version attribution, and the
/// catch-all only ever contributes the files neither source saw at all.
/// `resolve_modules`'s result, plus how many of the leading entries came
/// from an explicitly synced project model (`.vlie/project.json`) — those
/// roots are authoritative (a real Maven/Gradle build told us this exact
/// directory is source) and should not be second-guessed by the generic
/// `target/`/`build/` exclusion heuristic `walk_source_files`'s caller
/// applies to everything else. See `bootstrap_workspace`'s use of
/// `synced_root_count`.
pub(crate) struct ResolvedModules {
    pub(crate) model_fingerprint: u64,
    pub(crate) modules: Vec<ModuleRoots>,
    /// Whether a project model loaded, even if its build compiles no sources.
    pub(crate) synced: bool,
    pub(crate) synced_root_count: usize,
    pub(crate) workspace_descriptor: Option<PathBuf>,
    /// What reading the synced model warned of.
    pub(crate) model_warning: Option<String>,
    /// The working-set selection captured from the validated model.
    pub(crate) working_set: WorkingSet,
}

pub(crate) fn resolve_modules(workspace_root: &Path) -> ResolvedModules {
    resolve_modules_with_overlay(workspace_root, None)
}

pub(super) fn overlay_file_exists(path: &Path, overlay: Option<&VirtualRefOverlay<'_>>) -> bool {
    let Some(overlay) = overlay else {
        return path.is_file();
    };
    let canonical = Vfs::canonical_path(path);
    !overlay.removed.contains(&canonical)
        && (overlay.files.contains_key(&canonical) || path.is_file())
}

pub(super) fn resolve_modules_with_overlay(
    workspace_root: &Path,
    overlay: Option<&VirtualRefOverlay<'_>>,
) -> ResolvedModules {
    let SyncedModel { config, warning } = synced_model(workspace_root);
    let working_set = config
        .as_ref()
        .map(WorkingSet::from_config)
        .unwrap_or_default();
    let synced = config.is_some();
    let workspace_descriptor = config.as_ref().map_or_else(
        || build_descriptor(workspace_root),
        |config| {
            vlie_project::ProjectConfig::build_descriptor(
                workspace_root,
                config.build_system.as_deref(),
            )
            .or_else(|| {
                Some(vlie_common::join_path(
                    workspace_root,
                    Path::new(".vlie/project.json"),
                ))
            })
        },
    );
    let conventions = vlie_project::detect_project(workspace_root);
    let model_fingerprint = vlie_project::workspace_model_fingerprint(
        workspace_root,
        config.as_ref(),
        conventions.as_ref(),
    );
    let mut modules = config
        .and_then(|config| synced_modules(workspace_root, &config, overlay))
        .unwrap_or_default();
    let synced_root_count = modules.len();
    modules.extend(resolve_convention_modules(
        conventions.as_ref(),
        !synced,
        overlay,
    ));
    modules.push(ModuleRoots {
        classpath_incomplete: true,
        id: None,
        roots: vec![ModuleRoot::new(workspace_root.to_path_buf(), None)],
        versions: TargetVersions::default(),
        version_detected: false,
        deps: None,
        compilation_deps: BTreeMap::new(),
        compilations: BTreeMap::new(),
        tests: BTreeSet::new(),
        java_module: None,
        declared_java_module: None,
        javac: None,
        compilation_javac: BTreeMap::new(),
        descriptor: None,
        jar_releases: BTreeMap::new(),
        unpinned: BTreeSet::new(),
        unpinned_module: false,
        source_path: None,
        compilation_source_paths: BTreeMap::new(),
    });
    ResolvedModules {
        model_fingerprint,
        modules,
        synced,
        synced_root_count,
        workspace_descriptor,
        model_warning: warning,
        working_set,
    }
}

#[cfg(test)]
mod version_tests;

#[cfg(test)]
mod resolution_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod completeness_tests;

#[cfg(test)]
mod generator_tests;
