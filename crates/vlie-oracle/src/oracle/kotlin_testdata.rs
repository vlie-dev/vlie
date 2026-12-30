// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle --kotlin-testdata`: compare `vlie check` with `kotlinc`
//! on the Kotlin repository's `compiler/testData/diagnostics` suite (REQ-9707,
//! REQ-9713, ADR-0861).
//!
//! Each test file is parsed through [`vlie_common::parse_kotlin_testdata`],
//! which strips `<!NAME!>` diagnostic markers, splits `// FILE:` and
//! `// MODULE:` sections (including mixed `.kt` and `.java` files), and reads
//! compiler directives (`// LANGUAGE:`, `// LANGUAGE_VERSION:`,
//! `// API_VERSION:`, `// OPT_IN:`, `// JVM_TARGET:`, `// TARGET_BACKEND:`).
//! Tests targeting non-JVM backends are skipped; remaining tests are filtered
//! by [`KotlinSuite`] (`all`, `kotlin`, or `mixed`), staged into isolated
//! generated projects, and checked in parallel against `kotlinc` and `vlie`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::{KotlinTestBundle, Language, TargetPlatform, parse_kotlin_testdata};
use vlie_project::sync::{
    CompilationConfig, CompilerConfig, DependencyConfig, ModuleConfig, ModuleDepConfig,
    PROJECT_CONFIG_VERSION, ProjectConfig, SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

mod runs;

use runs::{ToolRun, ValidRuns, collect_runs, run_kotlinc_test, run_vlie_test};

use super::keymap::KeyMap;
use super::test_dependencies::{needs_annotations, test_dependencies};
use super::{KotlinStdlib, all_lints_toml, kotlin_stdlib, kotlin_version_for_report, report};

/// Which subset of Kotlin compiler `testData` tests `--kotlin-testdata` runs.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, ValueEnum)]
pub(crate) enum KotlinSuite {
    /// Both pure-Kotlin and mixed Java+Kotlin compiler tests.
    #[default]
    All,
    /// Pure-Kotlin compiler tests holding no `.java` files.
    Kotlin,
    /// Mixed compiler tests holding both `.kt` and `.java` files.
    Mixed,
}

impl KotlinSuite {
    fn includes(self, bundle: &KotlinTestBundle) -> bool {
        match self {
            Self::All => true,
            Self::Kotlin => !bundle.is_mixed(),
            Self::Mixed => bundle.is_mixed(),
        }
    }
}

/// The share of the matching tests one `--kotlin-testdata` run takes, written
/// `K/N` on the command line: the run takes every `N`th matching test,
/// starting with the `K`th, in file-name order. CI runs the `N` shards on
/// separate machines because one runner can't fit the pure-Kotlin suite's
/// one compiler run per test in a job's time limit.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Shard {
    /// Zero-based: shard `K` of the command line is `index` `K - 1`.
    index: usize,
    count: usize,
}

impl Shard {
    /// The one shard that takes every test.
    pub(crate) const ALL: Shard = Shard { index: 0, count: 1 };

    /// Whether the test at `ordinal` among the matching tests is this shard's.
    fn takes(self, ordinal: usize) -> bool {
        ordinal % self.count == self.index
    }
}

impl std::str::FromStr for Shard {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("expected a shard as K/N with 1 <= K <= N, got '{s}'");
        let (k, n) = s.split_once('/').ok_or_else(invalid)?;
        let k: usize = k.trim().parse().map_err(|_| invalid())?;
        let n: usize = n.trim().parse().map_err(|_| invalid())?;
        if k == 0 || k > n {
            return Err(invalid());
        }
        Ok(Shard {
            index: k - 1,
            count: n,
        })
    }
}

impl std::fmt::Display for Shard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.index + 1, self.count)
    }
}

/// One staged Kotlin compiler test ready to compile with `kotlinc` and check
/// with `vlie`.
struct StagedTest {
    /// The test's path under the scanned directory, naming it in the report.
    name: String,
    project_dir: PathBuf,
    bundle: KotlinTestBundle,
    /// Modules in declaration order, paired with their staged source root and
    /// staged files `(report_name, disk_path, language)`.
    modules: Vec<StagedModule>,
    /// The annotation definitions both tools see on every module's classpath.
    annotations: Option<PathBuf>,
}

struct StagedModule {
    name: String,
    deps: Vec<String>,
    friends: Vec<String>,
    refines: Vec<String>,
    root: PathBuf,
    files: Vec<(String, PathBuf, Language)>,
}

/// Runs `kotlinc` and `vlie check` on every matching Kotlin compiler test
/// under `paths` that `shard` takes, writing the JSON report to `out`. A test
/// that needs annotation definitions the `kotlinc` install doesn't ship is
/// an invalid comparison: neither tool runs it, the report lists it, and it
/// enters no figure, so a run holding only such tests still writes a report.
pub(super) fn run(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    kotlinc_home: &Path,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work).with_context(|| format!("clearing {}", work.display()))?;
    }
    fs::create_dir_all(work)?;

    let stdlib = kotlin_stdlib(kotlinc_home)?;
    run_with(&stdlib, paths, suite, shard, vlie, work, out)
}

/// [`run`] against the given Kotlin installation.
fn run_with(
    stdlib: &KotlinStdlib,
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    let (tests, skipped, invalid) = stage_tests(paths, suite, shard, work, stdlib)?;
    if tests.is_empty() && invalid.is_empty() {
        bail!("no matching Kotlin compiler tests under the given paths");
    }

    let plugin = if tests.is_empty() {
        None
    } else {
        let plugin_dir = work.join("type-plugin");
        fs::create_dir_all(&plugin_dir)?;
        let kotlin_home = stdlib
            .kotlinc
            .parent()
            .and_then(Path::parent)
            .context("kotlinc launcher has no installation directory")?;
        Some(super::type_records::kotlin_plugin(
            kotlin_home,
            &plugin_dir,
        )?)
    };
    let (javac, javac_version) = if tests.iter().any(|test| test.bundle.is_mixed()) {
        let root = super::workspace_root()?;
        let version = crate::jdk::pinned_version(&root)?;
        (
            Some(crate::jdk::javac(&crate::jdk::reference_jdk(
                None, &version,
            )?)),
            version,
        )
    } else {
        (None, "not run".to_string())
    };
    let compiler_runs: Vec<Result<ToolRun>> = tests
        .par_iter()
        .map(|test| run_kotlinc_test(&stdlib.kotlinc, test, plugin.as_deref(), javac.as_deref()))
        .collect();
    let vlie_runs: Vec<Result<ToolRun>> = tests
        .par_iter()
        .map(|test| run_vlie_test(vlie, test, &stdlib.jar, true))
        .collect();
    let runs = collect_runs(&tests, compiler_runs, vlie_runs);
    let ValidRuns {
        file_names,
        type_file_names,
        compiler: compiler_diagnostics,
        vlie: vlie_diagnostics,
        compiler_types,
        vlie_types,
        failed,
    } = runs;

    let mut versions = BTreeMap::new();
    versions.insert("javac".to_string(), javac_version);
    versions.insert(
        "kotlinc".to_string(),
        kotlin_version_for_report(Some(stdlib)),
    );

    let key_map = KeyMap::from_descriptors();
    let mut report = report::compare(
        &file_names,
        &compiler_diagnostics,
        &vlie_diagnostics,
        &key_map,
        versions,
    );
    report.inferred_types =
        report::compare_file_types(&type_file_names, &compiler_types, &vlie_types);
    report.failed_runs = failed;
    report.invalid_comparisons.clone_from(&invalid);

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    report::write_json_report(out, &report)?;

    let s = &report.summary;
    println!(
        "oracle (--kotlin-testdata, suite {suite:?}, shard {shard}): {} test(s) ({} Kotlin file(s), {} skipped, {} invalid); kotlinc {}",
        tests.len(),
        file_names.len(),
        skipped,
        invalid.len(),
        report
            .versions
            .get("kotlinc")
            .map_or("unknown", String::as_str)
    );
    println!(
        "failed runs: {} bundle run(s) left out of every figure for lacking a valid tool verdict",
        report.failed_runs.len()
    );
    for run in &report.failed_runs {
        println!("  {} ({}): {}", run.bundle, run.tool, run.reason);
    }
    println!(
        "acceptance: {} agree, {} false positive, {} false negative ({} file(s) the compiler accepts form the false-positive measure)",
        s.acceptance_agree,
        s.acceptance_false_positive,
        s.acceptance_false_negative,
        s.files_compiler_accepts
    );
    println!(
        "position: {} paired, {} compiler only, {} Vlie only",
        s.position_paired, s.position_compiler_only, s.position_vlie_only
    );
    println!(
        "code: {} match, {} differ, {} unmapped ({} distinct compiler key(s) no descriptor names)",
        s.code_match,
        s.code_differ,
        s.code_unmapped,
        report.unmapped_keys.len()
    );
    println!(
        "level: {} agree, {} false positive (compiler warns, Vlie errs), {} false negative (compiler errs, Vlie warns)",
        s.level_agree, s.level_false_positive, s.level_false_negative
    );
    println!(
        "vlie-only: {} diagnostic(s) with no compiler counterpart, outside every figure",
        report.vlie_only.len()
    );
    for name in &invalid {
        println!("invalid comparison (annotation definitions unavailable): {name}");
    }
    println!("report: {}", out.display());
    Ok(())
}

/// Discovers, parses, filters, and stages every `.kt` compiler test under
/// `paths` that `shard` takes, writing each test's `.vlie/project.json` and
/// `.vlie.toml`. The count returned is of the tests no shard runs; a test
/// another shard takes is neither staged nor counted. A test that needs
/// annotation definitions the `kotlinc` install doesn't ship is invalid:
/// neither tool runs it, and the third value names it, so it takes part in no
/// figure.
fn stage_tests(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    work: &Path,
    stdlib: &KotlinStdlib,
) -> Result<(Vec<StagedTest>, usize, Vec<String>)> {
    let mut staged = Vec::new();
    let mut invalid = Vec::new();
    let mut skipped = 0usize;
    let mut matching = 0usize;

    for (index, input) in paths.iter().enumerate() {
        let base = if input.is_file() {
            input.parent().unwrap_or(Path::new("."))
        } else {
            input.as_path()
        };
        for entry in WalkDir::new(input).sort_by_file_name() {
            let entry = entry.with_context(|| format!("reading {}", input.display()))?;
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("kt") {
                continue;
            }
            let raw =
                fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
            let default_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Test.kt");
            let bundle = parse_kotlin_testdata(&raw, default_name);
            if !bundle.directives.is_jvm_compatible()
                || bundle.has_non_jvm_platform_fragment()
                || !bundle.has_kotlin()
                || !suite.includes(&bundle)
            {
                skipped += 1;
                continue;
            }
            let ordinal = matching;
            matching += 1;
            if !shard.takes(ordinal) {
                continue;
            }

            let rel = path.strip_prefix(base).unwrap_or(path);
            let test_rel = if paths.len() > 1 {
                let prefix = input
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| !n.is_empty())
                    .map_or_else(|| index.to_string(), str::to_string);
                format!("{prefix}/{}", rel.to_string_lossy().replace('\\', "/"))
            } else {
                rel.to_string_lossy().replace('\\', "/")
            };

            if stdlib.annotations.is_none() && needs_annotations(&bundle) {
                invalid.push(test_rel);
                continue;
            }

            let project_dir = work.join("projects").join(format!("t{}", staged.len()));
            let test = stage_one_bundle(&project_dir, &test_rel, bundle, stdlib)?;
            staged.push(test);
        }
    }

    Ok((staged, skipped, invalid))
}

fn stage_one_bundle(
    project_dir: &Path,
    test_rel: &str,
    bundle: KotlinTestBundle,
    stdlib: &KotlinStdlib,
) -> Result<StagedTest> {
    let multi_file =
        bundle.modules.len() > 1 || bundle.modules.first().is_some_and(|m| m.files.len() > 1);
    let mut modules = Vec::with_capacity(bundle.modules.len());

    for (mod_idx, module) in bundle.modules.iter().enumerate() {
        let root = project_dir.join("src").join(format!("m{mod_idx}"));
        fs::create_dir_all(&root)?;
        let mut files = Vec::with_capacity(module.files.len());
        for file in &module.files {
            let disk = root.join(&file.name);
            if let Some(parent) = disk.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&disk, &file.content)?;
            let report_name = if multi_file {
                format!("{test_rel}::{}", file.name)
            } else {
                test_rel.to_string()
            };
            files.push((report_name, disk, file.language));
        }
        modules.push(StagedModule {
            name: module.name.clone(),
            deps: module.deps.clone(),
            friends: module.friends.clone(),
            refines: module.refines.clone(),
            root,
            files,
        });
    }

    let annotations = needs_annotations(&bundle)
        .then(|| stdlib.annotations.clone())
        .flatten();
    write_bundle_project(
        project_dir,
        &bundle,
        &modules,
        &test_dependencies(stdlib, annotations.as_deref()),
    )?;
    Ok(StagedTest {
        name: test_rel.to_string(),
        project_dir: project_dir.to_path_buf(),
        bundle,
        modules,
        annotations,
    })
}

fn make_source_root(root_str: &str, lang: &str) -> SourceRootConfig {
    SourceRootConfig {
        path: root_str.to_string(),
        kind: "source".to_string(),
        language: Some(lang.to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    }
}

fn write_bundle_project(
    project_dir: &Path,
    bundle: &KotlinTestBundle,
    modules: &[StagedModule],
    test_deps: &[DependencyConfig],
) -> Result<()> {
    let compiler = build_compiler_config(&bundle.directives);
    let uses_compilations = modules
        .iter()
        .any(|m| !m.refines.is_empty() || !m.friends.is_empty());
    let module_configs = if uses_compilations {
        vec![build_compilation_module(modules, test_deps, compiler)]
    } else {
        build_separate_modules(modules, test_deps, compiler.as_ref())
    };

    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: Some(true),
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("oracle".to_string()),
        working_set: Vec::new(),
        modules: module_configs,
        jar_pool: Vec::new(),
    };
    write_project_config(project_dir, &config).context("writing .vlie/project.json")?;
    let toml = project_dir.join(".vlie.toml");
    fs::write(&toml, all_lints_toml()).with_context(|| format!("writing {}", toml.display()))
}

fn build_compilation_module(
    modules: &[StagedModule],
    test_deps: &[DependencyConfig],
    compiler: Option<CompilerConfig>,
) -> ModuleConfig {
    let mut seen_names = FxHashSet::default();
    let unique_modules: Vec<&StagedModule> = modules
        .iter()
        .filter(|m| seen_names.insert(m.name.as_str()))
        .collect();
    let known_names: FxHashSet<&str> = unique_modules.iter().map(|m| m.name.as_str()).collect();
    // Keep only acyclic refinement edges in declaration order (earlier modules
    // are refined by later modules) so the generated model satisfies
    // `vlie_project`'s refinement graph validation.
    let mut earlier = FxHashSet::default();
    let mut valid_refines: FxHashMap<&str, Vec<String>> = FxHashMap::default();
    let mut refined_names = FxHashSet::default();
    for m in &unique_modules {
        let mut parents = Vec::new();
        for parent in &m.refines {
            if parent != &m.name && earlier.contains(parent.as_str()) && !parents.contains(parent) {
                parents.push(parent.clone());
                refined_names.insert(parent.as_str());
            }
        }
        valid_refines.insert(m.name.as_str(), parents);
        earlier.insert(m.name.as_str());
    }

    let mut source_roots = Vec::with_capacity(unique_modules.len() * 2);
    let mut compilations = Vec::with_capacity(unique_modules.len());
    for m in &unique_modules {
        let root_str = m.root.to_string_lossy().into_owned();
        source_roots.push(make_source_root(&root_str, "java"));
        source_roots.push(make_source_root(&root_str, "kotlin"));

        let mut depends_on = Vec::new();
        for dep in m.deps.iter().chain(&m.friends) {
            if dep != &m.name && known_names.contains(dep.as_str()) && !depends_on.contains(dep) {
                depends_on.push(dep.clone());
            }
        }
        let mut friend_compilations = Vec::new();
        for friend in &m.friends {
            if friend != &m.name
                && known_names.contains(friend.as_str())
                && !friend_compilations.contains(friend)
            {
                friend_compilations.push(friend.clone());
            }
        }
        let kmp_depends_on = valid_refines.remove(m.name.as_str()).unwrap_or_default();
        let target_platform = if refined_names.contains(m.name.as_str()) {
            TargetPlatform::Common
        } else {
            TargetPlatform::Jvm
        };
        compilations.push(CompilationConfig {
            name: m.name.clone(),
            source_roots: vec![root_str],
            scopes: vec!["compile".to_string()],
            depends_on,
            target_platform,
            friend_compilations,
            friend_module_compilations: Vec::new(),
            kmp_depends_on,
            ..Default::default()
        });
    }
    ModuleConfig {
        id: ":bundle".to_string(),
        display_name: Some("bundle".to_string()),
        path: Some(".".to_string()),
        source_roots,
        dependencies: test_deps.to_vec(),
        dependency_refs: Vec::new(),
        module_deps: Vec::new(),
        compiler,
        compilations,
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    }
}

fn build_separate_modules(
    modules: &[StagedModule],
    test_deps: &[DependencyConfig],
    compiler: Option<&CompilerConfig>,
) -> Vec<ModuleConfig> {
    let known_ids: FxHashMap<&str, String> = modules
        .iter()
        .map(|m| (m.name.as_str(), format!(":{}", m.name)))
        .collect();
    modules
        .iter()
        .map(|m| {
            let root_str = m.root.to_string_lossy().into_owned();
            let source_roots = vec![
                make_source_root(&root_str, "java"),
                make_source_root(&root_str, "kotlin"),
            ];
            let module_deps: Vec<ModuleDepConfig> = m
                .deps
                .iter()
                .filter_map(|dep| {
                    known_ids.get(dep.as_str()).map(|id| ModuleDepConfig {
                        id: id.clone(),
                        scope: "compile".to_string(),
                        exported: false,
                        compilation: None,
                    })
                })
                .collect();
            ModuleConfig {
                id: format!(":{}", m.name),
                display_name: Some(m.name.clone()),
                path: Some(root_str),
                source_roots,
                dependencies: test_deps.to_vec(),
                dependency_refs: Vec::new(),
                module_deps,
                compiler: compiler.cloned(),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }
        })
        .collect()
}

fn build_compiler_config(directives: &vlie_common::KotlinTestDirectives) -> Option<CompilerConfig> {
    let kotlin_args = directives.kotlinc_args();
    if directives.language_version.is_none()
        && directives.api_version.is_none()
        && kotlin_args.is_empty()
    {
        return None;
    }
    Some(CompilerConfig {
        java_release: None,
        java_source: None,
        java_target: None,
        kotlin_version: None,
        kotlin_api_version: directives.api_version.clone(),
        kotlin_language_version: directives.language_version.clone(),
        kotlin_plugin_ids: Vec::new(),
        annotation_processors: Vec::new(),
        java_compiler_args: Vec::new(),
        java_compiler_command_line: false,
        kotlin_compiler_args: kotlin_args,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod annotation_tests;
