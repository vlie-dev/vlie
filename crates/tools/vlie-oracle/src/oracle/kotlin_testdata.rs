// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle --kotlin-testdata`: compare `vlie check` with `kotlinc`
//! on the Kotlin repository's `compiler/testData/diagnostics` suite (REQ-9707,
//! REQ-6044, ADR-0861).
//!
//! Each test file is parsed through [`vlie_fixtures::parse_kotlin_testdata`],
//! which strips `<!NAME!>` diagnostic markers, splits `// FILE:` and
//! `// MODULE:` sections (including mixed `.kt` and `.java` files), and reads
//! compiler directives (`// LANGUAGE:`, `// LANGUAGE_VERSION:`,
//! `// API_VERSION:`, `// OPT_IN:`, `// JVM_TARGET:`, `// TARGET_BACKEND:`).
//! Tests targeting non-JVM backends are skipped; remaining tests are filtered
//! by [`KotlinSuite`] (`all`, `kotlin`, or `mixed`), staged into isolated
//! generated projects, and checked in parallel against `kotlinc` and `vlie`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{Language, TargetPlatform};
use vlie_fixtures::{KotlinTestBundle, parse_kotlin_testdata};
use vlie_sync_dispatch::sync::{
    CompilationConfig, CompilerConfig, DependencyConfig, ModuleConfig, ModuleDepConfig,
    PROJECT_CONFIG_VERSION, ProjectConfig, SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

pub mod runs;
pub mod subjects;

use runs::{ToolRun, ValidRuns, collect_runs, run_kotlinc_test, run_vlie_test};

use super::keymap::KeyMap;
use super::test_dependencies::{needs_annotations, test_dependencies};
use super::{KotlinStdlib, all_lints_toml, kotlin_stdlib, kotlinc_versions, report};

/// Which subset of Kotlin compiler `testData` tests `--kotlin-testdata` runs.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, ValueEnum)]
pub enum KotlinSuite {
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
/// starting with the `K`th, in file-name order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shard {
    /// Zero-based: shard `K` of the command line is `index` `K - 1`.
    pub index: usize,
    pub count: usize,
}

impl Shard {
    /// The one shard that takes every test.
    pub const ALL: Shard = Shard { index: 0, count: 1 };

    /// Whether the test at `ordinal` among the matching tests is this shard's.
    pub fn takes(self, ordinal: usize) -> bool {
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

/// Selects matching compiler fixtures by shard or an explicit list of report names.
#[derive(Clone, Copy)]
pub struct Selection<'a> {
    pub suite: KotlinSuite,
    pub shard: Shard,
    pub only: Option<&'a BTreeSet<String>>,
}

/// One staged Kotlin compiler test ready to compile with `kotlinc` and check
/// with `vlie`.
pub struct StagedTest {
    /// The test's path under the scanned directory, naming it in the report.
    pub name: String,
    pub project_dir: PathBuf,
    pub bundle: KotlinTestBundle,
    /// Modules in declaration order, paired with their staged source root and
    /// staged files `(report_name, disk_path, language)`.
    pub modules: Vec<StagedModule>,
    /// The annotation definitions both tools see on every module's classpath.
    pub annotations: Option<PathBuf>,
}

/// What [`stage_tests`] made of the tests it found.
pub struct StagedTests {
    /// The tests of the shard that both tools run.
    pub tests: Vec<StagedTest>,
    /// How many tests no shard runs, by the reason.
    pub skipped: BTreeMap<&'static str, usize>,
    /// The names of the shard's tests that need annotation definitions the
    /// `kotlinc` install doesn't ship. Neither tool runs one, so it takes part
    /// in no figure.
    pub invalid: Vec<String>,
}

pub struct StagedModule {
    pub name: String,
    pub deps: Vec<String>,
    pub friends: Vec<String>,
    pub refines: Vec<String>,
    pub root: PathBuf,
    pub files: Vec<(String, PathBuf, Language)>,
}

/// Runs `kotlinc` and `vlie check` on every matching Kotlin compiler test
/// under `paths` that `shard` takes, writing the JSON report to `out`. A test
/// that needs annotation definitions the `kotlinc` install doesn't ship is
/// an invalid comparison: neither tool runs it, the report lists it, and it
/// enters no figure, so a run holding only such tests still writes a report.
///
/// # Errors
///
/// A run whose tests all ended without a verdict measured nothing, which is
/// an error once the report names each.
pub fn run(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    kotlinc_home: &Path,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    run_selected(
        paths,
        Selection {
            suite,
            shard,
            only: None,
        },
        kotlinc_home,
        vlie,
        work,
        out,
    )
}

pub(super) fn run_selected(
    paths: &[PathBuf],
    selection: Selection<'_>,
    kotlinc_home: &Path,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    let _lock = super::clear_work(work)?;

    let stdlib = kotlin_stdlib(kotlinc_home)?;
    run_with_selection(&stdlib, paths, selection, vlie, work, out)
}

/// [`run`] against the given Kotlin installation.
pub fn run_with(
    stdlib: &KotlinStdlib,
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    run_with_selection(
        stdlib,
        paths,
        Selection {
            suite,
            shard,
            only: None,
        },
        vlie,
        work,
        out,
    )
}

fn run_with_selection(
    stdlib: &KotlinStdlib,
    paths: &[PathBuf],
    selection: Selection<'_>,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    let Selection { suite, shard, .. } = selection;
    let StagedTests {
        tests,
        skipped,
        invalid,
    } = stage_selection(paths, selection, work, stdlib)?;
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
    let ValidRuns {
        file_names,
        type_file_names,
        compiler: compiler_diagnostics,
        vlie: vlie_diagnostics,
        compiler_types,
        vlie_type_model,
        failed,
        unplaced,
    } = collect_runs(&tests, compiler_runs, vlie_runs);

    let mut versions = BTreeMap::new();
    versions.insert("javac".to_string(), javac_version);
    versions.insert(
        "kotlinc".to_string(),
        kotlinc_versions([stdlib.version.as_str()]),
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
        report::compare_file_types(&type_file_names, compiler_types, vlie_type_model);
    report.failed_runs = failed;
    report.unplaced = unplaced;
    report.invalid_comparisons = invalid;
    report.skipped = skipped;
    report::write_json_report(out, &report)?;

    writeln!(
        std::io::stdout(),
        "oracle (--kotlin-testdata, suite {suite:?}, shard {shard}): {} test(s) ({} Kotlin file(s), {} skipped, {} invalid); kotlinc {}",
        tests.len(),
        file_names.len(),
        report.skipped.values().sum::<usize>(),
        report.invalid_comparisons.len(),
        report.versions["kotlinc"]
    )
    .expect("writing oracle output");
    for (reason, tests) in &report.skipped {
        writeln!(std::io::stdout(), "skipped: {tests} test(s) {reason}")
            .expect("writing oracle output");
    }
    report::print_summary(&report);
    for name in &report.invalid_comparisons {
        writeln!(
            std::io::stdout(),
            "invalid comparison (annotation definitions unavailable): {name}"
        )
        .expect("writing oracle output");
    }
    writeln!(std::io::stdout(), "report: {}", out.display()).expect("writing oracle output");
    if !tests.is_empty() && file_names.is_empty() {
        bail!("no test's runs gave a verdict, so nothing was compared");
    }
    Ok(())
}

/// Discovers, parses, filters, and stages every `.kt` compiler test under
/// `paths` that `shard` takes, writing each test's `.vlie/project.json` and
/// `.vlie.toml`. A test another shard takes is neither staged nor counted.
pub fn stage_tests(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    work: &Path,
    stdlib: &KotlinStdlib,
) -> Result<StagedTests> {
    stage_selection(
        paths,
        Selection {
            suite,
            shard,
            only: None,
        },
        work,
        stdlib,
    )
}

/// Stages precisely the selected report names, rejecting stale or wrong-suite names.
pub fn stage_selection(
    paths: &[PathBuf],
    selection: Selection<'_>,
    work: &Path,
    stdlib: &KotlinStdlib,
) -> Result<StagedTests> {
    let Selection { suite, shard, only } = selection;
    anyhow::ensure!(
        only.is_none() || shard == Shard::ALL,
        "an explicit test list cannot be sharded"
    );
    let mut tests = Vec::new();
    let mut invalid = Vec::new();
    let mut skipped = BTreeMap::new();
    let toml = all_lints_toml();
    let mut matching = 0usize;
    let mut seen = BTreeSet::new();
    visit_tests(paths, |test_rel, bundle| {
        if let Some(reason) = skip_reason(&bundle, suite) {
            *skipped.entry(reason).or_default() += 1;
            return Ok(());
        }
        let ordinal = matching;
        matching += 1;
        if !shard.takes(ordinal) || only.is_some_and(|names| !names.contains(&test_rel)) {
            return Ok(());
        }
        if only.is_some() && !seen.insert(test_rel.clone()) {
            bail!("duplicate Kotlin compiler test: {test_rel}");
        }
        if stdlib.annotations.is_none() && needs_annotations(&bundle) {
            invalid.push(test_rel);
            return Ok(());
        }
        let project_dir = work.join("projects").join(format!("t{}", tests.len()));
        let test = stage_one_bundle(&project_dir, &test_rel, bundle, stdlib, &toml)?;
        tests.push(test);
        Ok(())
    })?;
    if let Some(names) = only {
        anyhow::ensure!(
            &seen == names,
            "selected Kotlin compiler tests missing or outside the suite: {:?}",
            names.difference(&seen).collect::<Vec<_>>()
        );
    }
    Ok(StagedTests {
        tests,
        skipped,
        invalid,
    })
}

/// Discovers report names and parses bundles identically for planning and execution.
fn visit_tests(
    paths: &[PathBuf],
    mut visit: impl FnMut(String, KotlinTestBundle) -> Result<()>,
) -> Result<()> {
    let prefixes = input_prefixes(paths);
    for (input, prefix) in paths.iter().zip(&prefixes) {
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
            let rel = path.strip_prefix(base).unwrap_or(path);
            let test_rel = format!("{prefix}{}", rel.to_string_lossy().replace('\\', "/"));
            visit(test_rel, bundle)?;
        }
    }
    Ok(())
}

/// Why neither tool runs `bundle` in a run of `suite`, or `None` when both do.
pub fn skip_reason(bundle: &KotlinTestBundle, suite: KotlinSuite) -> Option<&'static str> {
    if !bundle.directives.is_jvm_compatible() || bundle.has_non_jvm_platform_fragment() {
        Some("for another platform than the JVM")
    } else if !bundle.has_kotlin() {
        Some("without a Kotlin file")
    } else if !suite.includes(bundle) {
        Some("outside the suite")
    } else {
        None
    }
}

/// What the report's name of a test under each of `paths` starts with: nothing
/// for one input, and otherwise the input's file name, after its position when
/// two inputs share one.
fn input_prefixes(paths: &[PathBuf]) -> Vec<String> {
    if paths.len() < 2 {
        return vec![String::new(); paths.len()];
    }
    let names: Vec<String> = paths
        .iter()
        .map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    let distinct: FxHashSet<&str> = names.iter().map(String::as_str).collect();
    let apart = distinct.len() == names.len() && !distinct.contains("");
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            if apart {
                format!("{name}/")
            } else {
                format!("{index}/{name}/")
            }
        })
        .collect()
}

/// Writes one test's sources, project model and `toml` configuration under
/// `project_dir`.
pub fn stage_one_bundle(
    project_dir: &Path,
    test_rel: &str,
    bundle: KotlinTestBundle,
    stdlib: &KotlinStdlib,
    toml: &str,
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
        toml,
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
    toml: &str,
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
    let path = project_dir.join(".vlie.toml");
    fs::write(&path, toml).with_context(|| format!("writing {}", path.display()))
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
    // `vlie_sync_dispatch`'s refinement graph validation.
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

fn build_compiler_config(
    directives: &vlie_fixtures::KotlinTestDirectives,
) -> Option<CompilerConfig> {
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
