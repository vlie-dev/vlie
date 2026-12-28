// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven sync: invoke Maven goals to extract the project model.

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
mod generated;
#[cfg(test)]
mod lifecycle_tests;
mod pom;
#[cfg(test)]
mod pom_tests;
mod recovery;
#[cfg(test)]
mod recovery_tests;
mod toolchain;
mod tree;
mod unpacked;
mod version;

use std::path::{Path, PathBuf};
use std::process::Command;

use rustc_hash::{FxHashMap, FxHashSet};

use super::Extracted;
use super::options::{BuildTool, SyncError, SyncOptions};
use super::tool;
pub(super) use build::package_modules;
pub(crate) use compiler::drop_operands;

use super::config::{
    ClasspathItem, CompilerConfig, CompilerOutput, DependencyConfig, DependencyRef, FailedBuild,
    ModuleConfig, ModuleDepConfig, ProjectConfig,
};
use build::{built_since_last_change, compile_processors, previous_roots};
#[cfg(test)]
use compiler::JavaLevel;
use compiler::{source_root_config, source_root_config_impl};
use generated::{dir_has_source, generated_roots, missing_generated_sources};
use pom::{
    ReactorProject, module_coordinates, module_id, parse_reactor, reactor_member, read_pom_modules,
};
use recovery::reactor_classpaths;
use toolchain::{HostJdk, LocalRepository, Toolchains, dependency_config};
use unpacked::resolve_unpacked_archives;

/// The file, beside each module, its dependency list is written to.
pub(super) const DEPENDENCY_LIST: &str = ".vlie/dependencies.txt";

/// Turns off Maven's build cache extension for a model query.
pub(super) const NO_BUILD_CACHE: &str = "-Dmaven.build.cache.enabled=false";

/// Skip properties for common verification plugins that otherwise abort source
/// generation or annotation processing on parent POMs before child modules run.
pub(super) const VERIFICATION_SKIPS: &[&str] = &[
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
        .with_trust_policy(crate::TrustPolicy::ClientTrusted);
    super::sync_alone(root, &options, || extract(root, &options))
}

/// The model of the Maven build at `root` alone, which the caller writes.
///
/// # Errors
///
/// A [`SyncError`] when Maven gave no model.
pub(super) fn extract(root: &Path, options: &SyncOptions) -> Result<Extracted, SyncError> {
    let mvn = find_maven(root)?;
    let root = crate::trust::strip_verbatim_prefix(&root.canonicalize()?);
    let root = root.as_path();

    let mut project = ProjectConfig {
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: super::config::PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("maven".into()),
        build_files: None,
        modules: Vec::new(),
    };

    let module_list = read_pom_modules(root);
    let module_paths = if module_list.is_empty() {
        vec![String::from(".")]
    } else {
        module_list
    };

    let reactor_build = module_paths.len() > 1;
    let generate = options.resync
        || reactor_build
        || !built_since_last_change(root, &root.join("target"), &previous_roots(root));

    let ModelRun {
        mut reactor,
        failure,
    } = model_run(&mvn, root, generate, options)?;
    let root_failed = failure.is_some();
    if let Some(error) = failure {
        tracing::warn!(root = %root.display(), %error, "Maven failed for some modules");
        project.failed_builds.push(FailedBuild {
            path: ".".into(),
            error,
            unresolved_only: false,
        });
    }
    for project in &mut reactor {
        project.dir = super::build_inputs::resolved(&project.dir);
        project.build_dir = super::build_inputs::resolved(&project.build_dir);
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
    let toolchains = Toolchains::read();
    let host = HostJdk::find(root, options)?;
    compile_processors(
        &mvn,
        root,
        &reactor,
        &recovered.test,
        &host,
        &toolchains,
        options,
    )?;

    let unpacked_cache = root.join(".vlie/unpacked");
    let ids: Vec<String> = reactor.iter().map(|p| module_id(root, &p.dir)).collect();
    let mut pool = JarPool::default();
    for (index, project_info) in reactor.iter().enumerate() {
        options.check_cancelled()?;
        let mut source_roots = project_info.roots.clone();
        ant::recover_copies(root, &project_info.source_copies, &mut source_roots);
        let declared_generated_dirs = project_info
            .custom_generated_dirs
            .iter()
            .map(|(path, kind)| (path, *kind))
            .chain(
                project_info.lifecycle_generated_dirs.iter()
                    .map(|output| (&output.path, output.kind)),
            );
        for (dir, kind) in declared_generated_dirs.clone() {
            let path = dir.to_string_lossy().into_owned();
            if dir.is_dir() && !source_roots.iter().any(|r| r.path == path) && dir_has_source(dir) {
                source_roots.push(source_root_config_impl(&path, kind, true));
            }
        }
        // Each declared root reserves its boundary, including roots that are
        // empty or belong only to an extra compiler execution.
        let known: Vec<&Path> = source_roots
            .iter()
            .map(|r| Path::new(&r.path))
            .chain(declared_generated_dirs.map(|(dir, _)| dir.as_path()))
            .chain(
                project_info
                    .extra_executions
                    .iter()
                    .flat_map(|extra| extra.source_roots.iter().map(Path::new)),
            )
            .collect();
        let discovered = generated_roots(&project_info.build_dir, &known);
        source_roots.extend(discovered);
        let default_roots: FxHashSet<String> =
            source_roots.iter().map(|r| r.path.clone()).collect();
        for extra in &project_info.extra_executions {
            let kind = if extra.is_test { "test" } else { "source" };
            for root_path in &extra.source_roots {
                if !source_roots.iter().any(|r| r.path == *root_path) {
                    source_roots.push(source_root_config(root_path, kind));
                }
            }
        }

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
        let mut module_deps: Vec<ModuleDepConfig> = Vec::new();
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
                if let Some((sibling, compilation)) = reactor_member(&reactor, Path::new(path)) {
                    if sibling != index {
                        let edge = ModuleDepConfig {
                            id: ids[sibling].clone(),
                            scope: scope.to_string(),
                            exported: false,
                            compilation: compilation.clone(),
                        };
                        if !module_deps
                            .iter()
                            .any(|d| d.id == edge.id && d.compilation == edge.compilation)
                        {
                            module_deps.push(edge);
                        }
                        orders[slot].push(ClasspathItem::Compilation {
                            module: ids[sibling].clone(),
                            compilation: compilation.unwrap_or_else(|| "main".into()),
                        });
                    }
                    continue;
                }
                if let Some(dependency) = dependency_config(path, scope) {
                    let at = pool.intern(dependency);
                    if !dependency_refs.iter().any(|r| r.index == at) {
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
        let classpath_known = [
            recovered.compile.get(index).is_some_and(Option::is_some)
                || !compile_entries.is_empty(),
            recovered.test.get(index).is_some_and(Option::is_some) || !test_entries.is_empty(),
        ];
        if classpath_known.contains(&false)
            && module.unresolved_dependencies.is_empty()
            && !(root_failed && module.path.as_deref() == Some("."))
        {
            project.failed_builds.push(FailedBuild {
                path: module.path.clone().unwrap_or_else(|| ".".into()),
                error: "Maven did not resolve the module's classpath".into(),
                unresolved_only: false,
            });
        }
        let mut compilations = module.effective_compilations();
        // An execution that compiles every file of a root takes it from the
        // default compilations. One that selects files leaves them the roots
        // they had and only keeps out the roots no default compilation had.
        let mut extra_root_set: FxHashSet<&str> = FxHashSet::default();
        for extra in &project_info.extra_executions {
            for root_path in &extra.source_roots {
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
            compilation.generated_sources_incomplete = generation_unverified
                && missing_generated_sources(
                    &project_info.lifecycle_generated_dirs,
                    &project_info.roots,
                    kind,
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
        for extra in &project_info.extra_executions {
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
            let java_compiler_args =
                (!extra_args.is_empty() && extra_args != main_compiler_args).then_some(extra_args);
            compilations.push(super::config::CompilationConfig {
                kmp_variants: None,
                kmp_default_source_set: false,
                name: extra.name.clone(),
                source_roots: extra.source_roots.clone(),
                source_filter: extra.filter.clone(),
                scopes: if extra.is_test {
                    test_scopes.clone()
                } else {
                    main_scopes.clone()
                },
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
            });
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
pub(super) fn explicit_javac_output_dir(args: &[String], module_dir: &Path) -> Option<PathBuf> {
    let mut output = None;
    let mut i = 0;
    while i < args.len() {
        let word = args[i].as_str();
        if word == "-d" {
            if let Some(value) = args.get(i + 1)
                && !value.is_empty()
            {
                let path = Path::new(value);
                let resolved = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    module_dir.join(path)
                };
                output = Some(compiler::normalize_pom_path(&resolved.to_string_lossy()));
            }
            i += 2;
        } else if vlie_common::javac_option_takes_value(word) {
            i += 2;
        } else {
            i += 1;
        }
    }
    output
}

/// A usable reactor and any failure Maven reported while producing it.
struct ModelRun {
    reactor: Vec<ReactorProject>,
    failure: Option<String>,
}

/// The reactor's modules, in reactor order, from the one Maven run at `root`
/// that reads the model (REQ-9518): `help:effective-pom`, then, with
/// `generate`, every plugin execution bound up to `process-test-sources`
/// without javac (REQ-9511), then `dependency:tree` and `dependency:list`,
/// which write each module's dependency tree and then its dependencies with
/// their scope and file to one report. The tree resolves no archive, so it is
/// written for a module whose list fails on an unbuilt reactor sibling. Maven
/// runs every task one module at a time, so a phase that fails on a parent
/// skips the reads of every module below it, and those modules write no
/// report.
///
/// # Errors
///
/// What [`maven_run`] gives, and, when Maven can't describe the reactor, a
/// network failure (REQ-1140) or [`SyncError::MavenFailed`] with the first
/// relevant lines Maven reported (REQ-1142).
fn model_run(
    mvn: &Path,
    root: &Path,
    generate: bool,
    options: &SyncOptions,
) -> Result<ModelRun, SyncError> {
    let output_path = root.join(".vlie/effective-pom.xml");
    if let Some(parent) = output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::remove_file(&output_path).ok();
    let mut args = vec![
        "help:effective-pom".to_string(),
        format!("-Doutput={}", output_path.display()),
    ];
    if generate {
        // Stop at `process-test-sources` (before `test-compile`), skipping only
        // main javac: test source generators wired to `${maven.test.skip}` still
        // execute, and running before `dependency:list` ensures `generate-sources`
        // runs even when `dependency:list` fails on missing test-jars or zips.
        args.extend([
            "process-test-sources".to_string(),
            "-Dmaven.main.skip=true".to_string(),
        ]);
    }
    args.extend([
        "dependency:tree".to_string(),
        "-Dscope=test".to_string(),
        "-DoutputType=text".to_string(),
        "dependency:list".to_string(),
        "-DappendOutput=true".to_string(),
        "-DincludeScope=test".to_string(),
        "-DoutputAbsoluteArtifactFilename=true".to_string(),
        format!("-DoutputFile={DEPENDENCY_LIST}"),
    ]);
    // `-fn` plus verification-plugin skips: a failing check or plugin on one
    // module must not block downstream modules from generating sources.
    args.extend(VERIFICATION_SKIPS.iter().map(|s| (*s).to_string()));
    args.extend([
        NO_BUILD_CACHE.to_string(),
        "-fn".to_string(),
        "-q".to_string(),
    ]);
    let output = maven_run(&mut Command::new(mvn), &args, root, options)?;
    let xml = std::fs::read_to_string(&output_path).ok();
    std::fs::remove_file(&output_path).ok();
    let projects = xml.as_deref().map(parse_reactor).unwrap_or_default();
    if projects.is_empty() {
        return Err(
            tool::network_failure(&output, options.offline).unwrap_or_else(|| {
                SyncError::MavenFailed(tool::error_lines(BuildTool::Maven, &output))
            }),
        );
    }
    let failure = tool::maven_failure(&output);
    if failure.is_some()
        && let Some(network) = tool::network_failure(&output, options.offline)
    {
        tracing::warn!(root = %root.display(), error = %network, "the build needed the network");
    }
    Ok(ModelRun {
        reactor: projects,
        failure,
    })
}

/// One Maven run of `args` at `root`, in batch mode, offline under
/// `--offline` (REQ-9514), timed and stated on standard error (REQ-9515),
/// and killed past the sync's timeout (REQ-1130). Maven 3.9 outside batch
/// mode colors the reports it writes to a file, so a dependency list's path
/// would carry a color code (BUG-0972).
///
/// # Errors
///
/// What [`tool::run`] gives.
pub(super) fn maven_run(
    command: &mut Command,
    args: &[String],
    root: &Path,
    options: &SyncOptions,
) -> Result<std::process::Output, SyncError> {
    command.args(args).arg("-B").current_dir(root);
    if options.offline {
        command.arg("-o");
    }
    if let Some(repo) = super::process::fallback_maven_local_repo() {
        command.arg(format!("-Dmaven.repo.local={}", repo.display()));
    }
    if !options.settings.maven.profiles.is_empty() {
        command.arg(format!("-P{}", options.settings.maven.profiles.join(",")));
    }
    for (name, value) in &options.settings.maven.properties {
        command.arg(format!("-D{name}={value}"));
    }
    let started = std::time::Instant::now();
    let output = tool::run(command, BuildTool::Maven, options);
    options.report_info(&run_line(args, started.elapsed().as_secs_f64()));
    output
}

/// The output of a best-effort Maven run, which the sync goes on without:
/// `None` for one that couldn't start.
///
/// # Errors
///
/// An error that [`SyncError::ends_sync`], which no best-effort fallback
/// may hide.
fn best_effort(
    ran: Result<std::process::Output, SyncError>,
) -> Result<Option<std::process::Output>, SyncError> {
    match ran {
        Ok(output) => Ok(Some(output)),
        Err(e) if e.ends_sync() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The line `vlie sync` writes for one Maven run: its goals and phases, the
/// words that aren't options or an option's value, and its seconds.
fn run_line(args: &[String], seconds: f64) -> String {
    let mut goals = Vec::new();
    let mut value_next = false;
    for arg in args {
        if std::mem::take(&mut value_next) {
            continue;
        }
        if arg == "-pl" || arg == "-f" {
            value_next = true;
        } else if !arg.starts_with('-') {
            goals.push(arg.as_str());
        }
    }
    format!("Maven run: {}, {seconds:.1} s", goals.join(" "))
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

/// The Maven that runs the build at `root`: its wrapper, made executable
/// where it isn't (REQ-1139), else the `mvn` on `PATH`.
pub(super) fn find_maven(root: &Path) -> Result<PathBuf, SyncError> {
    let root = crate::trust::strip_verbatim_prefix(&root.canonicalize()?);
    if let Some(wrapper) = tool::find_wrapper(&root, crate::BuildSystem::Maven)? {
        tool::ensure_executable(&wrapper)?;
        return Ok(wrapper);
    }
    tool::find_system_tool(crate::BuildSystem::Maven).ok_or(SyncError::NoMaven)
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
    build::runs_processor_in_reactor(&level, classpath, &[], archives)
}
