// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Translate aspect-extracted Bazel Java, Kotlin, and Android JVM target
//! metadata into Vlie's [`ProjectConfig`] (REQ-9519, REQ-9522).

use std::io::Read;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use super::actions::{CompilerInputs, TargetActions};
use super::javac::{parse_javac_options, tokenize_javac_options};
pub use super::sources::{ArtifactFile, BazelArtifactSource, DiskBazelArtifactSource};
use super::sources::{StagingDirGuard, build_target_sources};
use vlie_sync_core::config::{
    ClasspathItem, CompilationConfig, CompilerConfig, DependencyConfig, DependencyRef,
    ModuleConfig, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
};
use vlie_sync_core::options::SyncError;

/// One file entry emitted by `vlie_aspect.bzl`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct AspectFile {
    /// Path relative to Bazel's `execution_root` (or workspace-relative for
    /// main-repository source files).
    pub(super) path: String,
    /// Short path relative to the target's package root / output root.
    #[serde(default)]
    pub(super) short_path: String,
}

/// Per-target JSON emitted by `vlie_aspect.bzl`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AspectTarget {
    /// Canonical workspace label, e.g. `//services/auth:auth_lib`.
    pub(super) label: String,
    /// Package path relative to the workspace root, empty for the root package.
    #[serde(default)]
    pub(super) package: String,
    /// Rule kind reported by the aspect.
    #[serde(default)]
    pub(super) kind: String,
    /// Whether this target is a test rule (`*_test`).
    #[serde(default)]
    pub(super) is_test: bool,
    /// Whether this target is known to compile Kotlin sources.
    #[serde(default)]
    pub(super) is_kotlin: bool,
    /// Resolved Java and Kotlin compiler actions.
    #[serde(default)]
    pub(super) actions: TargetActions,
    /// Whether the action query failed and may have omitted compiler inputs.
    /// Also set when an Android target has no action for its sources.
    #[serde(default)]
    pub(super) actions_incomplete: bool,
    /// Configured binary output root from the aspect.
    #[serde(default)]
    pub(super) output_root: String,
    /// Hand-written Java and Kotlin source files.
    #[serde(default)]
    pub(super) srcs: Vec<AspectFile>,
    /// Generated Java and Kotlin source files produced by rules or macros.
    #[serde(default)]
    pub(super) generated_srcs: Vec<AspectFile>,
    /// Generated `.srcjar` archives (from `srcs`, `genrule`, `java_proto_library`,
    /// or annotation processors).
    #[serde(default)]
    pub(super) generated_srcjars: Vec<AspectFile>,
    /// Compile classpath jars passed to the JVM compiler, in Bazel's order.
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

impl AspectTarget {
    /// Whether action discovery omitted compiler inputs.
    pub fn actions_incomplete(&self) -> bool {
        self.actions_incomplete
    }

    /// Whether this is an Android rule, whose providers can merge away
    /// compilation metadata.
    pub(super) fn is_android(&self) -> bool {
        self.kind.contains("android_")
    }

    /// Adopt the resolved compiler actions of a Kotlin or Android target.
    pub fn apply_actions(&mut self, actions: TargetActions) {
        if !(self.is_kotlin || self.is_android() || actions.kotlin.is_some()) {
            return;
        }
        self.is_kotlin |= actions.kotlin.is_some();
        if self.is_android() {
            let has_java = self
                .srcs
                .iter()
                .chain(&self.generated_srcs)
                .any(|file| file.path.ends_with(".java"));
            let kapt_java = actions
                .kapt
                .iter()
                .any(|action| !action.values("--generated_java_srcjar").is_empty());
            self.actions_incomplete =
                actions.java.is_none() && (has_java || kapt_java || actions.kotlin.is_none());
        }
        self.actions = actions;
    }
}

/// Convert a Bazel-reported path (execroot-relative or absolute) into an
/// absolute path on disk.
pub fn resolve_execroot_path(execution_root: &Path, raw: &str) -> PathBuf {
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
    let fallback_sep = if cfg!(windows) { ";" } else { ":" };
    std::env::join_paths(paths)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| {
            paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(fallback_sep)
        })
}

struct WorkspaceJarIndex {
    jar_to_compilation: FxHashMap<String, (String, String)>,
    target_compilations: FxHashMap<String, String>,
}

fn index_workspace_jars(execution_root: &Path, targets: &[AspectTarget]) -> WorkspaceJarIndex {
    let mut jar_to_compilation = FxHashMap::default();
    let mut target_compilations = FxHashMap::default();
    let mut auxiliary_jars: FxHashSet<&str> = FxHashSet::default();
    let mut index = |jar: &str, label: &str, comp_name: &str| {
        let owner = (label.to_owned(), comp_name.to_owned());
        jar_to_compilation
            .entry(jar.to_owned())
            .or_insert_with(|| owner.clone());
        let abs = slash_string(&resolve_execroot_path(execution_root, jar));
        jar_to_compilation.entry(abs).or_insert(owner);
    };
    // Actions establish ownership of actual source compiler outputs. Index
    // these before merged providers, which can re-expose a dependency's jar.
    for target in targets {
        let comp_name = if target.is_test { "test" } else { "main" };
        target_compilations.insert(target.label.clone(), comp_name.to_owned());
        let java_comp_name = if target.actions.kotlin.is_some()
            || (target.is_kotlin
                && target
                    .srcs
                    .iter()
                    .chain(&target.generated_srcs)
                    .any(|s| s.path.ends_with(".kt")))
        {
            format!("{comp_name}Java")
        } else {
            comp_name.to_owned()
        };
        let mut source_outputs: FxHashSet<&str> = FxHashSet::default();
        if let Some(action) = &target.actions.java {
            for jar in action.values("--output") {
                source_outputs.insert(jar.as_str());
                index(jar, &target.label, &java_comp_name);
            }
        }
        let kotlin_jars = target
            .actions
            .kotlin
            .iter()
            .flat_map(|action| {
                action
                    .values("--output")
                    .iter()
                    .chain(action.values("--abi_jar"))
            })
            .chain(
                target
                    .actions
                    .kapt
                    .iter()
                    .flat_map(|action| action.values("--kapt_generated_stub_jar")),
            );
        for jar in kotlin_jars {
            source_outputs.insert(jar.as_str());
            index(jar, &target.label, comp_name);
        }
        auxiliary_jars.extend(
            target
                .actions
                .auxiliary_outputs
                .iter()
                .chain(
                    target
                        .actions
                        .kapt
                        .iter()
                        .flat_map(|action| action.values("--kapt_generated_class_jar")),
                )
                .map(String::as_str),
        );
        let consumed: FxHashSet<&String> = [&target.actions.kotlin, &target.actions.java]
            .into_iter()
            .flatten()
            .flat_map(|action| action.values("--classpath"))
            .chain(&target.compile_classpath)
            .collect();
        for jar in target.compile_jars.iter().chain(&target.class_jars) {
            if consumed.contains(jar) && !source_outputs.contains(jar.as_str()) {
                auxiliary_jars.insert(jar.as_str());
            }
        }
    }
    for target in targets {
        let comp_name = if target.is_test { "test" } else { "main" };
        for jar in target.compile_jars.iter().chain(&target.class_jars) {
            // A resource jar consumed by one configured target remains an
            // archive even when another merged provider exposes the same jar.
            if !auxiliary_jars.contains(jar.as_str()) {
                index(jar, &target.label, comp_name);
            }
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

struct ModelArtifacts<'a> {
    execution_root: &'a Path,
    source: &'a dyn BazelArtifactSource,
}

fn build_target_compiler(artifacts: &ModelArtifacts<'_>, target: &AspectTarget) -> TargetCompiler {
    let execution_root = artifacts.execution_root;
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
        if boot_paths.iter().any(|p| !artifacts.source.exists(p)) {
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
    artifacts: &ModelArtifacts<'_>,
    target: &AspectTarget,
    scope: &str,
    index: &WorkspaceJarIndex,
    failed_targets: &FxHashSet<String>,
    jar_pool: &mut Vec<DependencyConfig>,
    jar_index: &mut FxHashMap<String, usize>,
) -> TargetClasspath {
    let execution_root = artifacts.execution_root;
    let mut classpath = Vec::new();
    let mut dependency_refs = Vec::new();
    let mut seen_dep_indices = FxHashSet::default();
    let mut module_deps = Vec::new();
    let mut seen_module_deps = FxHashSet::default();
    let exported_set: FxHashSet<&str> = target.exports.iter().map(String::as_str).collect();
    let mut incomplete = failed_targets.contains(&target.label);

    // The JVM model exposes Android boot jars as ordinary archives, as
    // Gradle does for its Android compilations.
    let android = target.is_android()
        || target
            .boot_classpath
            .iter()
            .chain(&target.compile_classpath)
            .any(|jar| {
                Path::new(jar)
                    .file_name()
                    .is_some_and(|name| name == "android.jar")
            });
    let android_boot = if android {
        target.boot_classpath.as_slice()
    } else {
        &[]
    };
    let mut seen_cp_items: FxHashSet<ClasspathItem> = FxHashSet::default();
    let mut push_cp = |item: ClasspathItem| {
        if seen_cp_items.insert(item.clone()) {
            classpath.push(item);
        }
    };
    let own_comp_name = if target.is_test {
        if !target.is_kotlin && target.actions.kotlin.is_some() {
            "testJava"
        } else {
            "test"
        }
    } else if !target.is_kotlin && target.actions.kotlin.is_some() {
        "mainJava"
    } else {
        "main"
    };
    for raw_jar in android_boot.iter().chain(&target.compile_classpath) {
        let abs_path = resolve_execroot_path(execution_root, raw_jar);
        let abs_str = slash_string(&abs_path);
        let workspace_match = index
            .jar_to_compilation
            .get(raw_jar)
            .or_else(|| index.jar_to_compilation.get(&abs_str));
        if let Some((dep_module, dep_comp)) = workspace_match {
            if dep_module == &target.label {
                if !target.is_kotlin && target.actions.kotlin.is_some() && dep_comp != own_comp_name
                {
                    push_cp(ClasspathItem::Compilation {
                        module: dep_module.clone(),
                        compilation: dep_comp.clone(),
                    });
                }
                continue;
            }
            if failed_targets.contains(dep_module) {
                incomplete = true;
            }
            push_cp(ClasspathItem::Compilation {
                module: dep_module.clone(),
                compilation: dep_comp.clone(),
            });
            if seen_module_deps.insert(dep_module.clone()) {
                module_deps.push(ModuleDepConfig {
                    id: dep_module.clone(),
                    scope: scope.to_owned(),
                    exported: exported_set.contains(dep_module.as_str()),
                    compilation: Some(dep_comp.clone()),
                });
            }
        } else {
            if !artifacts.source.exists(&abs_path) {
                incomplete = true;
            }
            let idx = intern_jar(jar_pool, jar_index, &abs_path, scope);
            push_cp(ClasspathItem::Archive { index: idx });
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

/// Use the actual action inputs in place of JavaInfo's aggregated metadata.
fn action_target(
    target: &AspectTarget,
    inputs: &CompilerInputs,
    kotlin: bool,
    artifacts: &ModelArtifacts<'_>,
    ksp2_cache: &mut FxHashMap<PathBuf, Vec<String>>,
) -> AspectTarget {
    let execution_root = artifacts.execution_root;
    let mut variant = target.clone();
    variant.is_kotlin = kotlin;
    variant.srcs.clear();
    variant.generated_srcs.clear();
    variant.generated_srcjars.clear();
    let mut file_by_path: FxHashMap<&str, &AspectFile> = FxHashMap::default();
    for f in target
        .srcs
        .iter()
        .chain(&target.generated_srcs)
        .chain(&target.generated_srcjars)
    {
        file_by_path.entry(f.path.as_str()).or_insert(f);
    }
    let file = |path: &String| {
        file_by_path
            .get(path.as_str())
            .map(|f| (*f).clone())
            .unwrap_or_else(|| AspectFile {
                path: path.clone(),
                short_path: path.clone(),
            })
    };
    for path in inputs.values("--sources").iter().filter(|path| {
        if kotlin {
            path.ends_with(".kt")
        } else {
            path.ends_with(".java")
        }
    }) {
        if path.starts_with("bazel-out/") {
            variant.generated_srcs.push(file(path));
        } else {
            variant.srcs.push(file(path));
        }
    }
    variant.generated_srcjars = inputs.values("--source_jars").iter().map(file).collect();
    if !kotlin {
        for generated in &target.generated_srcjars {
            if !variant
                .generated_srcjars
                .iter()
                .any(|f| f.path == generated.path)
            {
                variant.generated_srcjars.push(generated.clone());
            }
        }
        if target.is_android() {
            for path in inputs.values("--generated_sources_output") {
                if !variant.generated_srcjars.iter().any(|f| f.path == *path) {
                    variant.generated_srcjars.push(file(path));
                }
            }
        }
        variant.boot_classpath = inputs.values("--bootclasspath").to_vec();
    } else if target.is_android() {
        // The Kotlin action lists the Android platform on its classpath.
        variant.boot_classpath.clear();
    }
    variant.compile_classpath = inputs.values("--classpath").to_vec();
    variant.javac_options = inputs.values("--javacopts").to_vec();
    if let Some(system) = inputs.values("--system").first() {
        let system = if system == "none" {
            system.clone()
        } else {
            slash_string(&resolve_execroot_path(execution_root, system))
        };
        variant
            .javac_options
            .extend(["--system".to_owned(), system]);
    }
    variant.javac_options_tokenized = true;
    variant.annotation_processors = inputs.values("--processors").to_vec();
    variant.processor_classpath = inputs.values("--processorpath").to_vec();
    if kotlin {
        for action in [
            &target.actions.kapt,
            &target.actions.ksp,
            &target.actions.ksp2,
        ]
        .into_iter()
        .flatten()
        {
            for processor in action.values("--processors") {
                if !variant.annotation_processors.contains(processor) {
                    variant.annotation_processors.push(processor.clone());
                }
            }
            for path in action
                .values("--processorpath")
                .iter()
                .chain(action.values("--processor_classpath"))
            {
                if !variant.processor_classpath.contains(path) {
                    variant.processor_classpath.push(path.clone());
                }
            }
        }
        if let Some(ksp2) = &target.actions.ksp2 {
            for path in ksp2.values("--processor_classpath") {
                let jar = resolve_execroot_path(execution_root, path);
                let providers = ksp2_cache.entry(jar).or_insert_with_key(|jar_path| {
                    let Ok(file) = artifacts.source.open(jar_path) else {
                        return Vec::new();
                    };
                    let Ok(mut archive) = zip::ZipArchive::new(file) else {
                        return Vec::new();
                    };
                    let Ok(mut service) = archive.by_name(
                        "META-INF/services/com.google.devtools.ksp.processing.SymbolProcessorProvider",
                    ) else {
                        return Vec::new();
                    };
                    let mut text = String::new();
                    if service.read_to_string(&mut text).is_err() {
                        return Vec::new();
                    }
                    text.lines()
                        .map(|line| line.split('#').next().unwrap_or("").trim())
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect()
                });
                for provider in providers.iter() {
                    if !variant.annotation_processors.iter().any(|n| n == provider) {
                        variant.annotation_processors.push(provider.clone());
                    }
                }
            }
        }
    }
    variant
}

/// A model and its generated sources, awaiting acceptance by the extractor.
pub struct PreparedProject {
    /// Resolved configuration for the acceptance decision.
    pub(super) config: ProjectConfig,
    staging: StagingDirGuard,
    materialized_any: bool,
}

impl PreparedProject {
    /// Publish generated sources only for the model that will be returned.
    ///
    /// # Errors
    /// Returns an error if the staged generated-source tree cannot be
    /// published.
    pub fn commit(self, workspace_root: &Path) -> Result<ProjectConfig, SyncError> {
        self.staging.commit(workspace_root, self.materialized_any)?;
        Ok(self.config)
    }
}

/// Construct Vlie's project model and stage its generated sources.
///
/// # Errors
/// Returns an error if generated-source artifacts cannot be read or staged.
pub fn prepare_project_config(
    workspace_root: &Path,
    execution_root: &Path,
    targets: Vec<AspectTarget>,
    failed_targets: &FxHashSet<String>,
) -> Result<PreparedProject, SyncError> {
    prepare_project_config_from(
        &DiskBazelArtifactSource,
        workspace_root,
        execution_root,
        targets,
        failed_targets,
    )
}

/// Construct the model from supplied artifact observations, staging its
/// generated sources.
///
/// # Errors
/// Returns an error if generated-source artifacts cannot be read or staged.
pub fn prepare_project_config_from(
    source: &dyn BazelArtifactSource,
    workspace_root: &Path,
    execution_root: &Path,
    mut targets: Vec<AspectTarget>,
    failed_targets: &FxHashSet<String>,
) -> Result<PreparedProject, SyncError> {
    let artifacts = ModelArtifacts {
        execution_root,
        source,
    };
    // Keep a deterministic, usable configuration for each target's model.
    // Index outputs of the other built configurations as well so dependency
    // edges through platform transitions still resolve to their source module.
    targets.sort_by(|a, b| {
        let missing = |t: &AspectTarget| {
            (
                t.actions_incomplete(),
                t.is_kotlin && t.actions.kotlin.is_none(),
            )
        };
        a.label
            .cmp(&b.label)
            .then(missing(a).cmp(&missing(b)))
            .then(a.output_root.cmp(&b.output_root))
    });
    let index = index_workspace_jars(execution_root, &targets);
    targets.dedup_by(|a, b| a.label == b.label);
    let staging = StagingDirGuard::new(workspace_root)?;
    let mut jar_pool = Vec::new();
    let mut jar_index = FxHashMap::default();
    let mut ksp2_cache: FxHashMap<PathBuf, Vec<String>> = FxHashMap::default();
    let mut modules = Vec::with_capacity(targets.len());
    let mut materialized_any = false;

    for target in &targets {
        let comp_name = if target.is_test { "test" } else { "main" };
        let root_kind = if target.is_test { "test" } else { "source" };
        let scope = if target.is_test { "test" } else { "compile" };

        let mut variants = Vec::new();
        if let Some(inputs) = &target.actions.kotlin {
            variants.push((
                comp_name.to_owned(),
                action_target(target, inputs, true, &artifacts, &mut ksp2_cache),
            ));
            if let Some(java) = &target.actions.java {
                variants.push((
                    format!("{comp_name}Java"),
                    action_target(target, java, false, &artifacts, &mut ksp2_cache),
                ));
            }
        } else if let Some(java) = &target.actions.java {
            let has_kotlin_sources = target
                .srcs
                .iter()
                .chain(&target.generated_srcs)
                .any(|source| source.path.ends_with(".kt"));
            if target.is_kotlin && has_kotlin_sources {
                let mut missing = target.clone();
                missing.srcs.retain(|source| source.path.ends_with(".kt"));
                missing
                    .generated_srcs
                    .retain(|source| source.path.ends_with(".kt"));
                variants.push((comp_name.to_owned(), missing));
                variants.push((
                    format!("{comp_name}Java"),
                    action_target(target, java, false, &artifacts, &mut ksp2_cache),
                ));
            } else {
                variants.push((
                    comp_name.to_owned(),
                    action_target(target, java, false, &artifacts, &mut ksp2_cache),
                ));
            }
        } else {
            variants.push((comp_name.to_owned(), target.clone()));
        }
        let mut source_roots: Vec<vlie_sync_core::config::SourceRootConfig> = Vec::new();
        let mut dependency_refs = Vec::new();
        let mut seen_target_dep_refs: FxHashSet<usize> = FxHashSet::default();
        let mut module_deps = Vec::new();
        let mut seen_target_mod_deps: FxHashSet<String> = FxHashSet::default();
        let mut compilations = Vec::new();
        let mut module_compiler = None;
        for (name, variant) in &variants {
            let sources = build_target_sources(
                source,
                workspace_root,
                staging.path(),
                execution_root,
                variant,
                root_kind,
            )?;
            materialized_any |= sources.materialized_any;

            let mut compiler = build_target_compiler(&artifacts, variant);
            let kotlin_args = variant
                .is_kotlin
                .then(|| {
                    target.actions.kotlin.as_ref().map_or_else(
                        || Ok(Vec::new()),
                        |inputs| inputs.kotlin_args(execution_root),
                    )
                })
                .transpose()?;
            if let Some(args) = &kotlin_args {
                compiler.compiler.kotlin_compiler_args.clone_from(args);
                if let Some(inputs) = &target.actions.kotlin {
                    compiler.compiler.kotlin_api_version =
                        inputs.values("--kotlin_api_version").first().cloned();
                    compiler.compiler.kotlin_language_version =
                        inputs.values("--kotlin_language_version").first().cloned();
                }
            }
            let cp = build_target_classpath(
                &artifacts,
                variant,
                scope,
                &index,
                failed_targets,
                &mut jar_pool,
                &mut jar_index,
            );

            // Without a compiler action, neither the classpath nor what the
            // compilation generates is known.
            let actions_incomplete = variant.actions_incomplete()
                || (variant.is_kotlin && target.actions.kotlin.is_none());
            let generated_sources_incomplete = actions_incomplete
                || sources.generated_incomplete
                || failed_targets.contains(&target.label);
            let classpath_incomplete = cp.incomplete
                || compiler.boot_classpath_incomplete
                || actions_incomplete
                || variant
                    .processor_classpath
                    .iter()
                    .any(|path| !source.exists(&resolve_execroot_path(execution_root, path)));

            let mut qualified_friends = Vec::new();
            if variant.is_kotlin {
                for jar in target
                    .actions
                    .kotlin
                    .iter()
                    .flat_map(|inputs| inputs.values("--kotlin_friend_paths"))
                {
                    let absolute = slash_string(&resolve_execroot_path(execution_root, jar));
                    if let Some((module, compilation)) = index
                        .jar_to_compilation
                        .get(jar)
                        .or_else(|| index.jar_to_compilation.get(&absolute))
                    {
                        // Never emit a self-referential friend compilation.
                        if module == &target.label && compilation == name {
                            continue;
                        }
                        let friend = vlie_sync_core::CompilationReference {
                            module: module.clone(),
                            compilation: compilation.clone(),
                        };
                        if !qualified_friends.contains(&friend) {
                            qualified_friends.push(friend);
                        }
                    }
                }
            }
            let compilation = CompilationConfig {
                name: name.clone(),
                source_roots: sources.comp_source_roots,
                scopes: vec![scope.to_owned()],
                depends_on: if name == comp_name {
                    if variants.len() > 1 {
                        vec![format!("{comp_name}Java")]
                    } else {
                        Vec::new()
                    }
                } else {
                    vec![comp_name.to_owned()]
                },
                target_platform: Default::default(),
                friend_module_compilations: qualified_friends,
                friend_compilations: Vec::new(),
                kmp_depends_on: Vec::new(),
                kmp_variants: None,
                kmp_metadata_visibility: None,
                kmp_default_source_set: false,
                kotlin_compiler_args: kotlin_args,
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
            for root in sources.source_roots {
                if !source_roots
                    .iter()
                    .any(|r| r.path == root.path && r.language == root.language)
                {
                    source_roots.push(root);
                }
            }
            for dependency in cp.dependency_refs {
                if seen_target_dep_refs.insert(dependency.index) {
                    dependency_refs.push(dependency);
                }
            }
            for dependency in cp.module_deps {
                if seen_target_mod_deps.insert(dependency.id.clone()) {
                    module_deps.push(dependency);
                }
            }
            if let Some(existing) = &mut module_compiler {
                let existing: &mut CompilerConfig = existing;
                existing.java_release = compiler.compiler.java_release;
                existing.java_source = compiler.compiler.java_source;
                existing.java_target = compiler.compiler.java_target;
                existing.java_compiler_args = compiler.compiler.java_compiler_args;
                for processor in compiler.compiler.annotation_processors {
                    if !existing.annotation_processors.contains(&processor) {
                        existing.annotation_processors.push(processor);
                    }
                }
            } else {
                module_compiler = Some(compiler.compiler);
            }
            compilations.push(compilation);
        }

        let module_path = if target.package.is_empty() {
            ".".to_owned()
        } else {
            target.package.clone()
        };

        modules.push(ModuleConfig {
            id: target.label.clone(),
            display_name: Some(target.label.clone()),
            path: Some(module_path),
            source_roots,
            dependencies: Vec::new(),
            dependency_refs,
            module_deps,
            compiler: module_compiler,
            compilations,
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        });
    }

    let mut project = ProjectConfig {
        model_features: 0,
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
    Ok(PreparedProject {
        config: project,
        staging,
        materialized_any,
    })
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
