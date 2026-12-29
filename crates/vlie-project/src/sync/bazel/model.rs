// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Translate aspect-extracted Bazel Java target metadata into Vlie's
//! [`ProjectConfig`].

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;

use super::javac::{parse_javac_options, tokenize_javac_options};
use super::sources::{StagingDirGuard, build_target_sources};
use crate::sync::config::{
    ClasspathItem, CompilationConfig, CompilerConfig, DependencyConfig, DependencyRef,
    ModuleConfig, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
};
use crate::sync::options::SyncError;

/// One file entry emitted by `vlie_aspect.bzl`.
#[derive(Clone, Debug, Deserialize)]
pub(super) struct AspectFile {
    /// Path relative to Bazel's `execution_root` (or workspace-relative for
    /// main-repository source files).
    pub(super) path: String,
    /// Short path relative to the target's package root / output root.
    #[serde(default)]
    pub(super) short_path: String,
}

/// Per-target JSON emitted by `vlie_aspect.bzl`.
#[derive(Clone, Debug, Deserialize)]
pub(super) struct AspectTarget {
    /// Canonical workspace label, e.g. `//services/auth:auth_lib`.
    pub(super) label: String,
    /// Package path relative to the workspace root, empty for the root package.
    #[serde(default)]
    pub(super) package: String,
    /// Whether this target is a test rule (`*_test`).
    #[serde(default)]
    pub(super) is_test: bool,
    /// Hand-written `.java` source files.
    #[serde(default)]
    pub(super) srcs: Vec<AspectFile>,
    /// Generated `.java` source files produced by rules/macros.
    #[serde(default)]
    pub(super) generated_srcs: Vec<AspectFile>,
    /// Generated `.srcjar` archives (from `srcs`, `genrule`, `java_proto_library`,
    /// or annotation processors).
    #[serde(default)]
    pub(super) generated_srcjars: Vec<AspectFile>,
    /// Compile classpath jars passed to `javac`, in Bazel's order.
    #[serde(default)]
    pub(super) compile_classpath: Vec<String>,
    /// Bootclasspath jars reported by `compilation_info.boot_classpath`.
    #[serde(default)]
    pub(super) boot_classpath: Vec<String>,
    /// Compiler options passed to `javac`.
    #[serde(default)]
    pub(super) javac_options: Vec<String>,
    /// Whether `javac_options` entries are already shell-tokenized (set by
    /// `vlie_aspect.bzl` when `ctx.tokenize` was available).
    #[serde(default)]
    pub(super) javac_options_tokenized: bool,
    /// Annotation processor class names.
    #[serde(default)]
    pub(super) annotation_processors: Vec<String>,
    /// Annotation processor classpath jars.
    #[serde(default)]
    pub(super) processor_classpath: Vec<String>,
    /// Output class jars written by this target.
    #[serde(default)]
    pub(super) class_jars: Vec<String>,
    /// Output compile jars (ijars/hjars) written by this target.
    #[serde(default)]
    pub(super) compile_jars: Vec<String>,
    /// Direct main-repo `deps` labels.
    #[serde(default)]
    pub(super) deps: Vec<String>,
    /// Direct main-repo `exports` labels.
    #[serde(default)]
    pub(super) exports: Vec<String>,
    /// Target Java runtime home reported by the runtime toolchain, if any.
    #[serde(default)]
    pub(super) java_home: Option<String>,
}

/// Convert a Bazel-reported path (execroot-relative or absolute) into an
/// absolute path on disk.
pub(super) fn resolve_execroot_path(execution_root: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        execution_root.join(candidate)
    }
}

pub(super) fn slash_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn join_classpath_paths(paths: &[PathBuf]) -> String {
    std::env::join_paths(paths)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| {
            paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(":")
        })
}

struct WorkspaceJarIndex {
    jar_to_compilation: FxHashMap<String, (String, String)>,
    target_compilations: FxHashMap<String, String>,
}

fn index_workspace_jars(execution_root: &Path, targets: &[AspectTarget]) -> WorkspaceJarIndex {
    let mut jar_to_compilation = FxHashMap::default();
    let mut target_compilations = FxHashMap::default();
    for target in targets {
        let comp_name = if target.is_test { "test" } else { "main" }.to_owned();
        target_compilations.insert(target.label.clone(), comp_name.clone());
        for jar in target.compile_jars.iter().chain(&target.class_jars) {
            jar_to_compilation
                .entry(jar.clone())
                .or_insert_with(|| (target.label.clone(), comp_name.clone()));
            let abs = slash_string(&resolve_execroot_path(execution_root, jar));
            jar_to_compilation
                .entry(abs)
                .or_insert_with(|| (target.label.clone(), comp_name.clone()));
        }
    }
    WorkspaceJarIndex {
        jar_to_compilation,
        target_compilations,
    }
}

struct TargetCompiler {
    compiler: CompilerConfig,
    java_release: Option<u8>,
    java_source: Option<u8>,
    java_compiler_args: Vec<String>,
    java_home: Option<String>,
    java_output: Option<String>,
    boot_classpath_incomplete: bool,
}

fn build_target_compiler(execution_root: &Path, target: &AspectTarget) -> TargetCompiler {
    let tokenized_opts =
        tokenize_javac_options(&target.javac_options, target.javac_options_tokenized);
    let parsed_opts = parse_javac_options(&tokenized_opts);
    let had_cli_processors = !parsed_opts.processors.is_empty();

    let mut annotation_processors = target.annotation_processors.clone();
    for proc in parsed_opts.processors {
        if !annotation_processors.iter().any(|p| p == &proc) {
            annotation_processors.push(proc);
        }
    }

    let mut javac_args = tokenized_opts;
    if !annotation_processors.is_empty() && !had_cli_processors {
        javac_args.push("-processor".to_owned());
        javac_args.push(annotation_processors.join(","));
    }
    if !target.processor_classpath.is_empty() && !parsed_opts.has_processor_path {
        let paths: Vec<PathBuf> = target
            .processor_classpath
            .iter()
            .map(|p| resolve_execroot_path(execution_root, p))
            .collect();
        javac_args.push("-processorpath".to_owned());
        javac_args.push(join_classpath_paths(&paths));
    }

    let mut boot_classpath_incomplete = false;
    if !target.boot_classpath.is_empty()
        && parsed_opts.release.is_none()
        && !parsed_opts.has_system
        && !parsed_opts.has_boot_class_path
    {
        let boot_paths: Vec<PathBuf> = target
            .boot_classpath
            .iter()
            .map(|p| resolve_execroot_path(execution_root, p))
            .collect();
        if boot_paths.iter().any(|p| !p.exists()) {
            boot_classpath_incomplete = true;
        }
        javac_args.push("-bootclasspath".to_owned());
        javac_args.push(join_classpath_paths(&boot_paths));
    }

    let java_home = target
        .java_home
        .as_deref()
        .filter(|h| !h.is_empty())
        .map(|h| slash_string(&resolve_execroot_path(execution_root, h)));

    // Bazel's `class_jars` are `.jar` archives rather than `-d` class output
    // directories (`REQ-8721`); record `java_output` only when `javac_options`
    // explicitly passes `-d`.
    let java_output = parsed_opts
        .output_dir
        .as_deref()
        .map(|dir| slash_string(&resolve_execroot_path(execution_root, dir)));

    let compiler = CompilerConfig {
        java_release: parsed_opts.release,
        java_source: parsed_opts.source,
        java_target: parsed_opts.target,
        kotlin_version: None,
        kotlin_api_version: None,
        kotlin_language_version: None,
        kotlin_plugin_ids: Vec::new(),
        annotation_processors,
        java_compiler_args: javac_args.clone(),
        java_compiler_command_line: false,
        kotlin_compiler_args: Vec::new(),
    };

    TargetCompiler {
        compiler,
        java_release: parsed_opts.release,
        java_source: parsed_opts.source,
        java_compiler_args: javac_args,
        java_home,
        java_output,
        boot_classpath_incomplete,
    }
}

struct TargetClasspath {
    classpath: Vec<ClasspathItem>,
    dependency_refs: Vec<DependencyRef>,
    module_deps: Vec<ModuleDepConfig>,
    incomplete: bool,
}

fn build_target_classpath(
    execution_root: &Path,
    target: &AspectTarget,
    scope: &str,
    index: &WorkspaceJarIndex,
    failed_targets: &FxHashSet<String>,
    jar_pool: &mut Vec<DependencyConfig>,
    jar_index: &mut FxHashMap<String, usize>,
) -> TargetClasspath {
    let mut classpath = Vec::new();
    let mut dependency_refs = Vec::new();
    let mut seen_dep_indices = FxHashSet::default();
    let mut module_deps = Vec::new();
    let mut seen_module_deps = FxHashSet::default();
    let exported_set: FxHashSet<&str> = target.exports.iter().map(String::as_str).collect();
    let mut incomplete = failed_targets.contains(&target.label);

    for raw_jar in &target.compile_classpath {
        let abs_path = resolve_execroot_path(execution_root, raw_jar);
        let abs_str = slash_string(&abs_path);
        let workspace_match = index
            .jar_to_compilation
            .get(raw_jar)
            .or_else(|| index.jar_to_compilation.get(&abs_str));
        if let Some((dep_module, dep_comp)) = workspace_match {
            if dep_module == &target.label {
                continue;
            }
            if failed_targets.contains(dep_module) {
                incomplete = true;
            }
            let item = ClasspathItem::Compilation {
                module: dep_module.clone(),
                compilation: dep_comp.clone(),
            };
            if !classpath.contains(&item) {
                classpath.push(item);
            }
            if seen_module_deps.insert(dep_module.clone()) {
                module_deps.push(ModuleDepConfig {
                    id: dep_module.clone(),
                    scope: scope.to_owned(),
                    exported: exported_set.contains(dep_module.as_str()),
                    compilation: Some(dep_comp.clone()),
                });
            }
        } else {
            if !abs_path.exists() {
                incomplete = true;
            }
            let idx = intern_jar(jar_pool, jar_index, &abs_path, scope);
            let item = ClasspathItem::Archive { index: idx };
            if !classpath.contains(&item) {
                classpath.push(item);
            }
            if seen_dep_indices.insert(idx) {
                dependency_refs.push(DependencyRef {
                    index: idx,
                    scope: scope.to_owned(),
                });
            }
        }
    }

    for dep_label in target.deps.iter().chain(&target.exports) {
        if dep_label == &target.label {
            continue;
        }
        if failed_targets.contains(dep_label) {
            incomplete = true;
        }
        if let Some(dep_comp) = index.target_compilations.get(dep_label)
            && seen_module_deps.insert(dep_label.clone())
        {
            module_deps.push(ModuleDepConfig {
                id: dep_label.clone(),
                scope: scope.to_owned(),
                exported: exported_set.contains(dep_label.as_str()),
                compilation: Some(dep_comp.clone()),
            });
        }
    }

    TargetClasspath {
        classpath,
        dependency_refs,
        module_deps,
        incomplete,
    }
}

/// Build Vlie's [`ProjectConfig`] from aspect-extracted Bazel Java targets.
pub(super) fn build_project_config(
    workspace_root: &Path,
    execution_root: &Path,
    mut targets: Vec<AspectTarget>,
    failed_targets: &FxHashSet<String>,
) -> Result<ProjectConfig, SyncError> {
    targets.sort_by(|a, b| a.label.cmp(&b.label));
    targets.dedup_by(|a, b| a.label == b.label);

    let index = index_workspace_jars(execution_root, &targets);
    let staging = StagingDirGuard::new(workspace_root)?;
    let mut jar_pool = Vec::new();
    let mut jar_index = FxHashMap::default();
    let mut modules = Vec::with_capacity(targets.len());
    let mut materialized_any = false;

    for target in &targets {
        let comp_name = if target.is_test { "test" } else { "main" };
        let root_kind = if target.is_test { "test" } else { "source" };
        let scope = if target.is_test { "test" } else { "compile" };

        let sources = build_target_sources(
            workspace_root,
            staging.path(),
            execution_root,
            target,
            root_kind,
        )?;
        materialized_any |= sources.materialized_any;

        let compiler = build_target_compiler(execution_root, target);
        let cp = build_target_classpath(
            execution_root,
            target,
            scope,
            &index,
            failed_targets,
            &mut jar_pool,
            &mut jar_index,
        );

        let generated_sources_incomplete =
            sources.generated_incomplete || failed_targets.contains(&target.label);
        let classpath_incomplete = cp.incomplete || compiler.boot_classpath_incomplete;

        let compilation = CompilationConfig {
            name: comp_name.to_owned(),
            source_roots: sources.comp_source_roots,
            scopes: vec![scope.to_owned()],
            depends_on: Vec::new(),
            target_platform: Default::default(),
            friend_compilations: Vec::new(),
            kmp_depends_on: Vec::new(),
            kmp_variants: None,
            kmp_metadata_visibility: None,
            kmp_default_source_set: false,
            kotlin_compiler_args: None,
            java_release: compiler.java_release,
            java_source: compiler.java_source,
            java_compiler_args: Some(compiler.java_compiler_args),
            java_compiler_command_line: false,
            java_home: compiler.java_home,
            java_output: compiler.java_output,
            other_outputs: Vec::new(),
            classpath: cp.classpath,
            source_filter: sources.source_filter,
            classpath_incomplete,
            generated_sources_incomplete,
        };

        let module_path = if target.package.is_empty() {
            ".".to_owned()
        } else {
            target.package.clone()
        };

        modules.push(ModuleConfig {
            id: target.label.clone(),
            display_name: Some(target.label.clone()),
            path: Some(module_path),
            source_roots: sources.source_roots,
            dependencies: Vec::new(),
            dependency_refs: cp.dependency_refs,
            module_deps: cp.module_deps,
            compiler: Some(compiler.compiler),
            compilations: vec![compilation],
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        });
    }

    staging.commit(workspace_root, materialized_any)?;

    let mut project = ProjectConfig {
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("bazel".to_owned()),
        modules,
        jar_pool,
        working_set: Vec::new(),
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
    };
    project.relativize_sources(workspace_root);
    Ok(project)
}

fn intern_jar(
    pool: &mut Vec<DependencyConfig>,
    index: &mut FxHashMap<String, usize>,
    abs_path: &Path,
    scope: &str,
) -> usize {
    let key = slash_string(abs_path);
    if let Some(&idx) = index.get(&key) {
        return idx;
    }
    let artifact = abs_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("jar")
        .to_owned();
    let idx = pool.len();
    pool.push(DependencyConfig {
        id: key.clone(),
        group: String::new(),
        artifact,
        version: String::new(),
        classifier: None,
        path: key.clone(),
        source_path: None,
        scope: scope.to_owned(),
        direct: true,
    });
    index.insert(key, idx);
    idx
}
