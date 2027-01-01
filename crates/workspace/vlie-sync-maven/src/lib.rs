// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven sync: invoke Maven goals to extract the project model.

#[cfg(test)]
use vlie_test_support as _;

mod ant;
mod build;
#[cfg(test)]
mod compilation_tests;
mod compiler;
mod effective;
#[cfg(test)]
mod effective_tests;
mod extras;
#[cfg(all(test, unix))]
mod failure_tests;
#[cfg(test)]
#[cfg(unix)]
mod freshness_tests;
mod generated;
#[cfg(test)]
mod lifecycle_tests;
mod model_run;
mod pom;
#[cfg(test)]
mod pom_tests;
#[cfg(all(test, unix))]
mod processor_availability_tests;
mod reactor;
mod recovery;
#[cfg(test)]
mod recovery_tests;
mod runner;
mod toolchain;
mod tree;
mod unpacked;
mod version;

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

pub use build::package_modules;
use vlie_sync_core::Extracted;
#[cfg(test)]
use vlie_sync_core::options::BuildTool;
use vlie_sync_core::options::{SyncError, SyncOptions};

use build::{ModelLifecycle, compile_processors, model_lifecycle};
#[cfg(test)]
use compiler::JavaLevel;
use generated::{ModuleSourceRoots, generated_sources_incomplete, module_source_roots};
#[cfg(test)]
use pom::{ReactorIndex, parse_reactor};
use pom::{module_coordinates, module_id};
use recovery::reactor_classpaths;
#[cfg(test)]
use runner::run_line;
use runner::{best_effort, find_maven, maven_run};
use toolchain::{HostJdk, LocalRepository, Toolchains, dependency_config};
use unpacked::resolve_unpacked_archives;
use vlie_sync_core::config::{
    ClasspathItem, CompilerConfig, CompilerOutput, DependencyConfig, DependencyRef, FailedBuild,
    ModuleConfig, ModuleDepConfig, ProjectConfig,
};

/// The file, beside each module, its dependency list is written to.
pub(crate) const DEPENDENCY_LIST: &str = ".vlie/dependencies.txt";

/// Turns off Maven's build cache extension for a model query.
pub(crate) const NO_BUILD_CACHE: &str = "-Dmaven.build.cache.enabled=false";

/// Skip properties for common verification plugins that otherwise abort source
/// generation or annotation processing on parent POMs before child modules run.
pub(crate) const VERIFICATION_SKIPS: &[&str] = &[
    "-Drat.skip=true",
    "-Denforcer.skip=true",
    "-Dcheckstyle.skip=true",
    "-Dspotless.check.skip=true",
    "-Dspotless.apply.skip=true",
    "-Danimal.sniffer.skip=true",
    "-Dforbiddenapis.skip=true",
    "-Djacoco.skip=true",
];

/// Sync the Maven build at `root` alone, with no build nested in it, and
/// write its model to `.vlie/project.json`.
///
/// The model returned is the one written, the user's working set included
/// (REQ-9907). Under [`SyncOptions::resync`] the model an earlier sync left
/// is removed first, so a resync that fails leaves none (REQ-8698).
///
/// # Errors
///
/// A [`SyncError`] when the sync wrote no model: no Maven, no JVM, a Maven
/// that ran past [`SyncOptions::timeout`], or one that described no reactor.
#[cfg(test)]
fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_sync_core::sync_alone(root, &options, || extract(root, &options))
}

#[cfg(test)]
pub(crate) struct MavenOnlyBackend;

#[cfg(test)]
impl vlie_sync_core::SyncBackend for MavenOnlyBackend {
    fn extract(
        &self,
        root: &Path,
        options: &SyncOptions,
        build_system: vlie_project_model::BuildSystem,
        _scope: vlie_project_model::ExtractionScope,
        _input_hashes: &std::collections::BTreeMap<String, String>,
    ) -> Result<Extracted, SyncError> {
        match build_system {
            vlie_project_model::BuildSystem::Maven => extract(root, options),
            _ => Err(SyncError::NoBuild),
        }
    }

    fn package_maven_modules(
        &self,
        root: &Path,
        modules: &[String],
        nested_rel: &str,
        options: &SyncOptions,
    ) -> Result<(), SyncError> {
        package_modules(root, modules, nested_rel, options)
    }
}

#[cfg(test)]
pub(crate) fn sync_maven_full(
    root: &Path,
    options: &SyncOptions,
) -> Result<ProjectConfig, SyncError> {
    vlie_sync_core::sync_locked(
        root,
        options,
        Some(vlie_project_model::BuildSystem::Maven),
        &MavenOnlyBackend,
    )
}

/// The model of the Maven build at `root` alone, which the caller writes.
///
/// # Errors
///
/// A [`SyncError`] when Maven gave no model.
pub fn extract(root: &Path, options: &SyncOptions) -> Result<Extracted, SyncError> {
    let mvn = find_maven(root, options)?;
    let root = vlie_project_model::trust::strip_verbatim_prefix(&root.canonicalize()?);
    let root = root.as_path();

    let mut project = ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: vlie_sync_core::config::PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("maven".into()),
        build_files: None,
        modules: Vec::new(),
    };

    let lifecycle = if options.resync || options.build {
        ModelLifecycle::Generate
    } else {
        model_lifecycle(root)
    };
    let generate = lifecycle == ModelLifecycle::Generate;

    let model_run::ModelRun {
        mut reactor,
        failure,
        downloads,
    } = model_run::run(&mvn, root, &lifecycle, options)?;
    let root_failed = failure.is_some();
    if let Some(error) = failure {
        tracing::warn!(root = %root.display(), %error, "Maven failed for some modules");
        project.failed_builds.push(FailedBuild {
            path: ".".into(),
            error,
            unresolved_only: false,
            downloads,
        });
    }
    for project in &mut reactor {
        project.dir = vlie_sync_inputs::build_inputs::resolved(&project.dir);
        project.build_dir = vlie_sync_inputs::build_inputs::resolved(&project.build_dir);
        project.paths_resolved = true;
    }
    reactor.retain(|project| project.dir.starts_with(root));

    let repository = std::cell::OnceCell::new();
    let local = LocalRepository {
        mvn: &mvn,
        root,
        options,
        path: &repository,
    };
    let mut recovered = reactor_classpaths(&mvn, root, &reactor, generate, &local, options)?;
    options.check_cancelled()?;
    // Artifact paths need the actual repository root for their coordinates.
    // Recovery may already have evaluated it in its own Maven invocation.
    if recovered
        .compile
        .iter()
        .chain(&recovered.test)
        .flatten()
        .flatten()
        .any(|entry| Path::new(entry).extension().is_some())
        || reactor.iter().any(|p| {
            !p.unpacked_archives.is_empty()
                || !p.level.processor_path.is_empty()
                || !p.test_level.processor_path.is_empty()
                || p.extra_executions
                    .iter()
                    .any(|e| !e.level.processor_path.is_empty())
        })
    {
        local.ensure()?;
    }
    let toolchains = Toolchains::read(options.sync_environment());
    let host = HostJdk::find(root, options)?;
    let processors = compile_processors(&local, &reactor, &recovered, &host, &toolchains)?;

    let unpacked_cache = root.join(".vlie/unpacked");
    let ids: Vec<String> = reactor.iter().map(|p| module_id(root, &p.dir)).collect();
    let reactor_index = pom::ReactorIndex::new(&reactor);
    let mut pool = JarPool::default();
    for (index, project_info) in reactor.iter().enumerate() {
        options.check_cancelled()?;
        let ModuleSourceRoots {
            roots: source_roots,
            default_roots,
            extra_roots,
        } = module_source_roots(root, project_info);

        let compile_recovered = recovered.compile.get(index).is_some_and(Option::is_some);
        let test_recovered = recovered.test.get(index).is_some_and(Option::is_some);
        let mut compile_entries = recovered
            .compile
            .get(index)
            .cloned()
            .flatten()
            .unwrap_or_default();
        let mut test_entries = recovered
            .test
            .get(index)
            .cloned()
            .flatten()
            .unwrap_or_default();
        let (compile_unpacked, test_unpacked) =
            resolve_unpacked_archives(&project_info.unpacked_archives, &local, &unpacked_cache);
        for archive in compile_unpacked {
            if !compile_entries.contains(&archive) {
                compile_entries.push(archive);
            }
        }
        for archive in test_unpacked {
            if !test_entries.contains(&archive) {
                test_entries.push(archive);
            }
        }
        let mut dependency_refs: Vec<DependencyRef> = Vec::new();
        let mut seen_dep_refs: FxHashSet<usize> = FxHashSet::default();
        let mut module_deps: Vec<ModuleDepConfig> = Vec::new();
        let mut seen_module_deps: FxHashSet<(usize, Option<String>)> = FxHashSet::default();
        let mut orders: [Vec<ClasspathItem>; 2] = [Vec::new(), Vec::new()];
        orders[1].push(ClasspathItem::Compilation {
            module: ids[index].clone(),
            compilation: "main".into(),
        });
        for (slot, (scope, entries)) in [("compile", &compile_entries), ("test", &test_entries)]
            .into_iter()
            .enumerate()
        {
            for path in entries {
                if let Some((sibling, compilation)) =
                    reactor_index.lookup(&reactor, Path::new(path), local.evaluated_path())
                {
                    if sibling != index {
                        if seen_module_deps.insert((sibling, compilation.clone())) {
                            module_deps.push(ModuleDepConfig {
                                id: ids[sibling].clone(),
                                scope: scope.to_string(),
                                exported: false,
                                compilation: compilation.clone(),
                            });
                        }
                        orders[slot].push(ClasspathItem::Compilation {
                            module: ids[sibling].clone(),
                            compilation: compilation.unwrap_or_else(|| "main".into()),
                        });
                    }
                    continue;
                }
                if let Some(dependency) = dependency_config(path, scope, local.evaluated_path()) {
                    let at = pool.intern(dependency);
                    if seen_dep_refs.insert(at) {
                        dependency_refs.push(DependencyRef {
                            index: at,
                            scope: scope.to_string(),
                        });
                    }
                    orders[slot].push(ClasspathItem::Archive { index: at });
                }
            }
        }

        let level = &project_info.level;
        let mut java_compiler_args = level.javac_args(&local);
        if level.preview && !java_compiler_args.iter().any(|a| a == "--enable-preview") {
            java_compiler_args.push("--enable-preview".to_string());
        }
        let main_compiler_args = java_compiler_args.clone();
        let compiler = (level.release.is_some()
            || level.source.is_some()
            || !java_compiler_args.is_empty()
            || project_info.kotlin_options.present)
            .then(|| CompilerConfig {
                java_release: level.release,
                java_source: level.source,
                java_target: None,
                kotlin_version: project_info.kotlin_options.version.clone(),
                kotlin_api_version: project_info.kotlin_options.api.clone(),
                kotlin_language_version: project_info.kotlin_options.language.clone(),
                kotlin_plugin_ids: project_info.kotlin_options.plugin_ids.clone(),
                annotation_processors: Vec::new(),
                java_compiler_args,
                java_compiler_command_line: false,
                kotlin_compiler_args: project_info.kotlin_options.args.clone(),
            });

        let path = project_info
            .dir
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"))
            .unwrap_or_default();
        let unresolved_dependencies = recovered
            .unresolved
            .get_mut(index)
            .map(std::mem::take)
            .unwrap_or_default();
        let mut module = ModuleConfig {
            dependency_refs,
            id: ids[index].clone(),
            display_name: Some(if path.is_empty() {
                ".".into()
            } else {
                path.clone()
            }),
            path: Some(if path.is_empty() { ".".into() } else { path }),
            source_roots,
            dependencies: Vec::new(),
            module_deps,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies,
            compiler,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: project_info.declared_java_module.clone(),
            coordinates: module_coordinates(&project_info.coordinates),
        };
        let classpath_known = [compile_recovered, test_recovered];
        if classpath_known.contains(&false)
            && module.unresolved_dependencies.is_empty()
            && !(root_failed && module.path.as_deref() == Some("."))
        {
            project.failed_builds.push(FailedBuild {
                path: module.path.clone().unwrap_or_else(|| ".".into()),
                error: "Maven did not resolve the module's classpath".into(),
                unresolved_only: false,
                downloads: Vec::new(),
            });
        }
        let mut compilations = module.effective_compilations();
        // An execution that compiles every file of a root takes it from the
        // default compilations. One that selects files leaves them the roots
        // they had and only keeps out the roots no default compilation had.
        let mut extra_root_set: FxHashSet<&str> = FxHashSet::default();
        for (extra, roots) in project_info.extra_executions.iter().zip(&extra_roots) {
            for root_path in roots {
                if extra.filter.is_none() || !default_roots.contains(root_path) {
                    extra_root_set.insert(root_path);
                }
            }
        }
        if !extra_root_set.is_empty() {
            for compilation in &mut compilations {
                compilation
                    .source_roots
                    .retain(|r| !extra_root_set.contains(r.as_str()));
            }
            compilations.retain(|c| !c.source_roots.is_empty());
            // A compilation that took a root from every other one leaves its
            // dependents with no edge to the ones that are gone.
            let surviving: FxHashSet<String> =
                compilations.iter().map(|c| c.name.clone()).collect();
            for compilation in &mut compilations {
                compilation.depends_on.retain(|d| surviving.contains(d));
                compilation
                    .friend_compilations
                    .retain(|d| surviving.contains(d));
            }
        }
        let has_main = compilations.iter().any(|c| c.name == "main");
        let has_test = compilations.iter().any(|c| c.name == "test");
        let main_scopes = compilations
            .iter()
            .find(|c| c.name == "main")
            .map(|c| c.scopes.clone())
            .unwrap_or_else(|| vec!["compile".into()]);
        let test_scopes = compilations
            .iter()
            .find(|c| c.name == "test")
            .map(|c| c.scopes.clone())
            .unwrap_or_else(|| vec!["compile".into(), "test".into()]);
        let main_classpath = classpath_known[0].then(|| orders[0].clone());
        let test_classpath = classpath_known[1].then(|| {
            let mut cp = orders[1].clone();
            if !has_main && !cp.is_empty() {
                cp.remove(0);
            }
            cp
        });
        // Dependency recovery cannot prove that the original lifecycle ran.
        // If it did not reach reporting, consult each declared output after
        // all generation and compilation attempts have finished.
        let generation_unverified =
            !generate || (root_failed && !recovered.lifecycle_reached[index]);
        for compilation in &mut compilations {
            let slot = usize::from(compilation.name == "test");
            let kind = if slot == 1 { "test" } else { "source" };
            compilation.generated_sources_incomplete = generated_sources_incomplete(
                project_info,
                &module,
                compilation,
                kind,
                generation_unverified,
                true,
                (processors[index].defaults[slot] && !processors[index].verified[slot])
                    .then_some(project_info.processor_outputs[slot].as_path()),
            );
            let kotlin = &project_info.kotlin_options;
            // The effective POM already includes inherited plugin settings.
            compilation.kotlin_compiler_args = kotlin.executions[slot].clone();
            if slot == 1 {
                let test_level = &project_info.test_level;
                if test_level.release != level.release || test_level.source != level.source {
                    compilation.java_release = test_level.release;
                    compilation.java_source = test_level.source;
                }
                let mut test_args = test_level.javac_args(&local);
                if test_level.preview && !test_args.iter().any(|a| a == "--enable-preview") {
                    test_args.push("--enable-preview".to_string());
                }
                if test_args != main_compiler_args {
                    compilation.java_compiler_args = Some(test_args);
                }
            }
            compilation.java_home = project_info.toolchains[slot]
                .as_deref()
                .and_then(|spec| toolchains.home(spec))
                .or_else(|| {
                    host.compatible_toolchain(
                        module.release_of(compilation),
                        module.source_of(compilation),
                        &toolchains,
                    )
                });
            let effective_args = compilation
                .java_compiler_args
                .as_deref()
                .unwrap_or(&main_compiler_args);
            let effective_output = explicit_javac_output_dir(effective_args, &project_info.dir)
                .unwrap_or_else(|| project_info.outputs[slot].clone());
            compilation.java_output = Some(effective_output.to_string_lossy().into_owned());
            if project_info.kotlin {
                compilation.other_outputs.push(CompilerOutput {
                    compiler: "kotlinc".into(),
                    path: project_info.outputs[slot].to_string_lossy().into_owned(),
                });
            }
            for &compiler_name in &project_info.companion_compilers {
                if !compilation
                    .other_outputs
                    .iter()
                    .any(|o| o.compiler == compiler_name)
                {
                    compilation.other_outputs.push(CompilerOutput {
                        compiler: compiler_name.into(),
                        path: project_info.outputs[slot].to_string_lossy().into_owned(),
                    });
                }
            }
            if classpath_known[slot] {
                compilation.classpath = std::mem::take(&mut orders[slot]);
                if slot == 1 && !has_main {
                    compilation.classpath.remove(0);
                }
            }
        }
        let extra_main_names: Vec<String> = project_info
            .extra_executions
            .iter()
            .filter(|e| !e.is_test)
            .map(|e| e.name.clone())
            .collect();
        if !extra_main_names.is_empty()
            && let Some(test_comp) = compilations.iter_mut().find(|c| c.name == "test")
        {
            let mut deps = extra_main_names.clone();
            for existing in &test_comp.depends_on {
                if !deps.contains(existing) {
                    deps.push(existing.clone());
                }
            }
            test_comp.friend_compilations = deps.clone();
            test_comp.depends_on = deps;
        }
        for (extra_index, (extra, roots)) in project_info
            .extra_executions
            .iter()
            .zip(extra_roots)
            .enumerate()
        {
            let slot = usize::from(extra.is_test);
            let mut depends_on = Vec::new();
            if extra.is_test {
                depends_on.extend(extra_main_names.iter().cloned());
                if has_main {
                    depends_on.push("main".into());
                }
                if compilations.iter().any(|c| c.name == "test") {
                    depends_on.push("test".into());
                }
            } else if has_main {
                depends_on.push("main".into());
            }
            let mut extra_args = extra.level.javac_args(&local);
            if extra.level.preview && !extra_args.iter().any(|a| a == "--enable-preview") {
                extra_args.push("--enable-preview".to_string());
            }
            let extra_output = explicit_javac_output_dir(&extra_args, &project_info.dir)
                .or_else(|| extra.output.clone())
                .unwrap_or_else(|| project_info.outputs[slot].clone());
            let java_compiler_args = (extra_args != main_compiler_args).then_some(extra_args);
            let mut compilation = vlie_sync_core::config::CompilationConfig {
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                name: extra.name.clone(),
                source_roots: roots,
                source_filter: extra.filter.clone(),
                scopes: if extra.is_test {
                    test_scopes.clone()
                } else {
                    main_scopes.clone()
                },
                friend_module_compilations: Vec::new(),
                friend_compilations: if extra.is_test {
                    depends_on.clone()
                } else {
                    Vec::new()
                },
                depends_on,
                target_platform: Default::default(),
                kmp_depends_on: Vec::new(),
                kotlin_compiler_args: None,
                java_release: extra.level.release.or(level.release),
                java_source: extra.level.source.or(level.source),
                java_compiler_args,
                java_compiler_command_line: false,
                java_home: project_info.toolchains[slot]
                    .as_deref()
                    .and_then(|spec| toolchains.home(spec))
                    .or_else(|| {
                        host.compatible_toolchain(
                            extra.level.release.or(level.release),
                            extra.level.source.or(level.source),
                            &toolchains,
                        )
                    }),
                java_output: Some(extra_output.to_string_lossy().into_owned()),
                other_outputs: Vec::new(),
                classpath: if extra.is_test {
                    test_classpath.clone().unwrap_or_default()
                } else {
                    main_classpath.clone().unwrap_or_default()
                },
                classpath_incomplete: false,
                generated_sources_incomplete: false,
            };
            let kind = if extra.is_test { "test" } else { "source" };
            let default_missing = if extra.is_test { !has_test } else { !has_main };
            compilation.generated_sources_incomplete = generated_sources_incomplete(
                project_info,
                &module,
                &compilation,
                kind,
                generation_unverified,
                default_missing,
                (processors[index].extras[extra_index] && !processors[index].verified[slot])
                    .then_some(extra.processor_output.as_path()),
            );
            compilations.push(compilation);
        }
        module.compilations = compilations;
        project.modules.push(module);
    }
    project.jar_pool = pool.entries;
    project.module_edges_complete = Some(recovered.compile.iter().all(Option::is_some));
    Ok(Extracted {
        config: project,
        raw_output: None,
    })
}

/// The last `-d <dir>` passed in `args`, resolved against `module_dir`,
/// respecting javac's option-operand grammar and preserving verbatim path
/// spelling.
pub(crate) fn explicit_javac_output_dir(args: &[String], module_dir: &Path) -> Option<PathBuf> {
    let mut output = None;
    let mut i = 0;
    while i < args.len() {
        let word = args[i].as_str();
        if word == "-d" {
            if let Some(value) = args.get(i + 1) {
                let path = Path::new(value);
                let resolved = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    module_dir.join(path)
                };
                output = Some(compiler::normalize_pom_path(&resolved.to_string_lossy()));
            }
            i += 2;
        } else if vlie_core::javac_option_takes_value(word) {
            i += 2;
        } else {
            i += 1;
        }
    }
    output
}

#[derive(Default)]
struct JarPool {
    entries: Vec<DependencyConfig>,
    index: FxHashMap<String, usize>,
}

impl JarPool {
    fn intern(&mut self, dependency: DependencyConfig) -> usize {
        if let Some(&at) = self.index.get(&dependency.path) {
            return at;
        }
        let at = self.entries.len();
        self.index.insert(dependency.path.clone(), at);
        self.entries.push(dependency);
        at
    }
}

#[cfg(test)]
fn runs_processor(
    args: &[String],
    classpath: Option<&[String]>,
    archives: &mut FxHashMap<String, bool>,
) -> bool {
    let level = JavaLevel {
        args: args.to_vec(),
        ..JavaLevel::default()
    };
    let empty_index = ReactorIndex::new(&[]);
    build::runs_processor_in_reactor(&level, classpath, &[], &empty_index, None, archives)
}
