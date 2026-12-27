// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask oracle --kotlin-testdata`: compare `vlie check` with `kotlinc`
//! on `JetBrains/kotlin`'s `compiler/testData/diagnostics` suite (REQ-9707,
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
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use vlie_common::{KotlinTestBundle, Language, parse_kotlin_testdata};
use vlie_project::sync::{
    CompilerConfig, DependencyConfig, ModuleConfig, ModuleDepConfig, PROJECT_CONFIG_VERSION,
    ProjectConfig, SourceRootConfig, write_project_config,
};
use walkdir::WalkDir;

use super::keymap::KeyMap;
use super::parse::{Level, ToolDiagnostic, parse_kotlinc_line, parse_vlie_line};
use super::report::FailedRun;
use super::{KotlinStdlib, all_lints_toml, check_command, kotlin_stdlib, report, tool_version};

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
}

struct StagedModule {
    name: String,
    deps: Vec<String>,
    root: PathBuf,
    files: Vec<(String, PathBuf, Language)>,
}

/// Runs `kotlinc` and `vlie check` on every matching Kotlin compiler test
/// under `paths` that `shard` takes, writing the JSON report to `out`.
pub(super) fn run(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    vlie: &Path,
    work: &Path,
    out: &Path,
) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work).with_context(|| format!("clearing {}", work.display()))?;
    }
    fs::create_dir_all(work)?;

    let stdlib = kotlin_stdlib()?;
    let (tests, skipped) = stage_tests(paths, suite, shard, work, &stdlib)?;
    if tests.is_empty() {
        bail!("no matching Kotlin compiler tests under the given paths");
    }

    let compiler_runs: Vec<Result<ToolRun>> = tests
        .par_iter()
        .map(|test| run_kotlinc_test(Path::new("kotlinc"), test))
        .collect();
    let vlie_runs: Vec<Result<ToolRun>> = tests
        .par_iter()
        .map(|test| run_vlie_test(vlie, test, &stdlib.jar))
        .collect();
    let runs = collect_runs(&tests, compiler_runs, vlie_runs)?;
    let ValidRuns {
        file_names,
        compiler: compiler_diagnostics,
        vlie: vlie_diagnostics,
        failed,
    } = runs;

    let mut versions = BTreeMap::new();
    versions.insert("javac".to_string(), "not run".to_string());
    versions.insert(
        "kotlinc".to_string(),
        tool_version("kotlinc", &["-version"]),
    );

    let key_map = KeyMap::from_descriptors();
    let mut report = report::compare(
        &file_names,
        &compiler_diagnostics,
        &vlie_diagnostics,
        &key_map,
        versions,
    );
    report.failed_runs = failed;

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, serde_json::to_string_pretty(&report)?)
        .with_context(|| format!("writing {}", out.display()))?;

    let s = &report.summary;
    println!(
        "oracle (--kotlin-testdata, suite {suite:?}, shard {shard}): {} test(s) ({} Kotlin file(s), {} skipped); kotlinc {}",
        tests.len(),
        file_names.len(),
        skipped,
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
    println!("report: {}", out.display());
    Ok(())
}

/// Discovers, parses, filters, and stages every `.kt` compiler test under
/// `paths` that `shard` takes, writing each test's `.vlie/project.json` and
/// `.vlie.toml`. The count returned is of the tests no shard runs; a test
/// another shard takes is neither staged nor counted.
fn stage_tests(
    paths: &[PathBuf],
    suite: KotlinSuite,
    shard: Shard,
    work: &Path,
    stdlib: &KotlinStdlib,
) -> Result<(Vec<StagedTest>, usize)> {
    let mut staged = Vec::new();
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

            let project_dir = work.join("projects").join(format!("t{}", staged.len()));
            let test = stage_one_bundle(&project_dir, &test_rel, bundle, stdlib)?;
            staged.push(test);
        }
    }

    Ok((staged, skipped))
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
            root,
            files,
        });
    }

    write_bundle_project(project_dir, &bundle, &modules, stdlib)?;
    Ok(StagedTest {
        name: test_rel.to_string(),
        project_dir: project_dir.to_path_buf(),
        bundle,
        modules,
    })
}

fn write_bundle_project(
    project_dir: &Path,
    bundle: &KotlinTestBundle,
    modules: &[StagedModule],
    stdlib: &KotlinStdlib,
) -> Result<()> {
    let stdlib_dep = DependencyConfig {
        id: format!("org.jetbrains.kotlin:kotlin-stdlib:{}", stdlib.version),
        group: "org.jetbrains.kotlin".to_string(),
        artifact: "kotlin-stdlib".to_string(),
        version: stdlib.version.clone(),
        classifier: None,
        path: stdlib.jar.to_string_lossy().into_owned(),
        source_path: None,
        scope: "compile".to_string(),
        direct: true,
    };

    let known_ids: FxHashMap<&str, String> = modules
        .iter()
        .map(|m| (m.name.as_str(), format!(":{}", m.name)))
        .collect();

    let compiler = build_compiler_config(&bundle.directives);

    let module_configs: Vec<ModuleConfig> = modules
        .iter()
        .map(|m| {
            let root_str = m.root.to_string_lossy().into_owned();
            let make_root = |lang: &str| SourceRootConfig {
                path: root_str.clone(),
                kind: "source".to_string(),
                language: Some(lang.to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            };
            let source_roots = vec![make_root("java"), make_root("kotlin")];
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
                dependencies: vec![stdlib_dep.clone()],
                dependency_refs: Vec::new(),
                module_deps,
                compiler: compiler.clone(),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                unresolved_dependencies: Vec::new(),
            }
        })
        .collect();

    let config = ProjectConfig {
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

/// What one tool run on one staged test yields: the diagnostics it printed
/// and, when the run can't stand as that tool's verdict, why.
struct ToolRun {
    diagnostics: Vec<ToolDiagnostic>,
    failure: Option<String>,
}

impl ToolRun {
    fn failed(reason: String) -> Self {
        Self {
            diagnostics: Vec::new(),
            failure: Some(reason),
        }
    }
}

/// The first line the tool printed, cut to a length a report line can hold.
fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    line.map_or_else(String::new, |l| {
        let cut: String = l.chars().take(200).collect();
        format!(": {cut}")
    })
}

/// Names how a child exited when the exit can't produce a verdict, or `None`
/// when the exit is one of `valid` codes.
fn abnormal_exit(status: std::process::ExitStatus, valid: &[i32]) -> Option<String> {
    match status.code() {
        Some(code) if valid.contains(&code) => None,
        Some(code) => Some(format!("exited with status {code}")),
        None => Some("ended without an exit status (killed by a signal)".to_string()),
    }
}

/// Compiles every module of `test` with `kotlinc` in dependency order, passing
/// both `.kt` and `.java` files of each module so `kotlinc` checks mixed
/// Java+Kotlin tests against Java declarations.
///
/// The compiler's verdict stands only when it exits `0`, or exits `1` after
/// printing an error on a staged source file. Any other exit, such as `2` for
/// an internal error, or an error exit with no source diagnostic, is a failed
/// run that holds no verdict.
fn run_kotlinc_test(kotlinc: &Path, test: &StagedTest) -> Result<ToolRun> {
    let mut diagnostics = Vec::new();
    let mut outputs: FxHashMap<&str, PathBuf> = FxHashMap::default();
    let directive_args = test.bundle.directives.kotlinc_args();

    for (idx, module) in test.modules.iter().enumerate() {
        let has_kt = module.files.iter().any(|(_, _, l)| *l == Language::Kotlin);
        if !has_kt {
            continue;
        }
        let classes = test.project_dir.join("classes").join(format!("m{idx}"));
        fs::create_dir_all(&classes)?;

        let mut command = Command::new(kotlinc);
        command.arg("-Xrender-internal-diagnostic-names");
        command.args(&directive_args);

        let dep_paths: Vec<PathBuf> = module
            .deps
            .iter()
            .filter_map(|dep| outputs.get(dep.as_str()).cloned())
            .collect();
        if !dep_paths.is_empty() {
            let joined =
                std::env::join_paths(&dep_paths).context("joining module classpath for kotlinc")?;
            command.arg("-cp").arg(&joined);
            let friends: Vec<String> = dep_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            command.arg(format!("-Xfriend-paths={}", friends.join(",")));
        }

        command.arg("-d").arg(&classes);
        for (_, path, _) in &module.files {
            command.arg(path);
        }

        let output = command
            .output()
            .context("running kotlinc — is it on PATH?")?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut source_error = false;
        for line in stderr.lines() {
            if let Some(mut diagnostic) = parse_kotlinc_line(line)
                && let Some((report_name, _, lang)) = find_module_file(module, &diagnostic.file)
            {
                source_error |= diagnostic.level == Level::Error;
                if *lang == Language::Kotlin {
                    diagnostic.file = report_name.clone();
                    diagnostics.push(diagnostic);
                }
            }
        }
        if let Some(exit) = abnormal_exit(output.status, &[0, 1]) {
            return Ok(ToolRun::failed(format!(
                "kotlinc {exit}{}",
                first_line(&stderr)
            )));
        }
        if output.status.code() == Some(1) && !source_error {
            return Ok(ToolRun::failed(format!(
                "kotlinc exited with status 1 and printed no source error{}",
                first_line(&stderr)
            )));
        }
        outputs.insert(module.name.as_str(), classes);
    }

    Ok(ToolRun {
        diagnostics,
        failure: None,
    })
}

/// Checks `test` with `vlie check`. Its verdict stands only when it exits `0`
/// (no error) or `1` (errors reported); any other exit is a failed run.
fn run_vlie_test(vlie: &Path, test: &StagedTest, stdlib_jar: &Path) -> Result<ToolRun> {
    let output = check_command(vlie)
        .args(["--jobs", "1"])
        .arg("--config")
        .arg(test.project_dir.join(".vlie.toml"))
        .arg("--project")
        .arg(&test.project_dir)
        .current_dir(&test.project_dir)
        .env("KOTLIN_STDLIB", stdlib_jar)
        .env("VLIE_NO_DAEMON", "1")
        .output()
        .with_context(|| format!("running {}", vlie.display()))?;

    if let Some(exit) = abnormal_exit(output.status, &[0, 1]) {
        return Ok(ToolRun::failed(format!(
            "vlie check {exit}{}",
            first_line(&String::from_utf8_lossy(&output.stderr))
        )));
    }
    let mut diagnostics = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(mut diagnostic) = parse_vlie_line(line)
            && let Some((report_name, _, lang)) = find_test_file(test, &diagnostic.file)
            && *lang == Language::Kotlin
        {
            diagnostic.file = report_name.clone();
            diagnostics.push(diagnostic);
        }
    }
    Ok(ToolRun {
        diagnostics,
        failure: None,
    })
}

/// The comparisons both tools completed, and the runs that left none.
struct ValidRuns {
    /// The Kotlin files of the valid comparisons: the acceptance denominator.
    file_names: Vec<String>,
    compiler: Vec<ToolDiagnostic>,
    vlie: Vec<ToolDiagnostic>,
    failed: Vec<FailedRun>,
}

/// Pairs each test's `kotlinc` and `vlie` runs. A test whose either run
/// failed is no comparison: neither tool's output, nor its files, enter a
/// figure, and every failed run is named with its bundle and reason.
fn collect_runs(
    tests: &[StagedTest],
    compiler_runs: Vec<Result<ToolRun>>,
    vlie_runs: Vec<Result<ToolRun>>,
) -> Result<ValidRuns> {
    let mut valid = ValidRuns {
        file_names: Vec::new(),
        compiler: Vec::new(),
        vlie: Vec::new(),
        failed: Vec::new(),
    };
    for ((test, compiler), vlie) in tests.iter().zip(compiler_runs).zip(vlie_runs) {
        let (compiler, vlie) = (compiler?, vlie?);
        let mut failed = false;
        for (tool, run) in [("kotlinc", &compiler), ("vlie", &vlie)] {
            if let Some(reason) = &run.failure {
                failed = true;
                valid.failed.push(FailedRun {
                    bundle: test.name.clone(),
                    tool,
                    reason: reason.clone(),
                });
            }
        }
        if failed {
            continue;
        }
        valid.file_names.extend(
            test.modules
                .iter()
                .flat_map(|m| m.files.iter())
                .filter(|(_, _, lang)| *lang == Language::Kotlin)
                .map(|(name, _, _)| name.clone()),
        );
        valid.compiler.extend(compiler.diagnostics);
        valid.vlie.extend(vlie.diagnostics);
    }
    Ok(valid)
}

fn find_module_file<'a>(
    module: &'a StagedModule,
    printed: &str,
) -> Option<&'a (String, PathBuf, Language)> {
    let printed = printed.replace('\\', "/");
    module.files.iter().find(|(_, path, _)| {
        path.to_string_lossy()
            .replace('\\', "/")
            .ends_with(&printed)
    })
}

fn find_test_file<'a>(
    test: &'a StagedTest,
    printed: &str,
) -> Option<&'a (String, PathBuf, Language)> {
    test.modules
        .iter()
        .find_map(|module| find_module_file(module, printed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_stdlib(dir: &Path) -> KotlinStdlib {
        KotlinStdlib {
            jar: dir.join("kotlin-stdlib.jar"),
            version: "2.4.20".to_string(),
        }
    }

    /// A diagnostic cut from `vlie check`'s list would read as compiler-only,
    /// so the run asks for the whole list: the stand-in `vlie` reports its
    /// finding only then.
    #[cfg(unix)]
    #[test]
    fn a_kotlin_test_run_asks_vlie_for_every_diagnostic() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.kt");
        let vlie = dir.path().join("vlie");
        fs::write(
            &vlie,
            r#"#!/bin/sh
case "$*" in *"--limit 0"*) ;; *) exit 0 ;; esac
echo '{"file":"a.kt","severity":"error","code":"K08001","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}'
"#,
        )
        .unwrap();
        fs::set_permissions(&vlie, fs::Permissions::from_mode(0o755)).unwrap();
        let test = StagedTest {
            name: "a.kt".to_string(),
            project_dir: dir.path().to_path_buf(),
            bundle: parse_kotlin_testdata("fun f() {}\n", "a.kt"),
            modules: vec![StagedModule {
                name: "main".to_string(),
                deps: Vec::new(),
                root: dir.path().to_path_buf(),
                files: vec![("a.kt".to_string(), file, Language::Kotlin)],
            }],
        };

        let found = run_vlie_test(&vlie, &test, &dir.path().join("stdlib.jar")).unwrap();
        assert_eq!(found.diagnostics.len(), 1);
    }

    #[test]
    fn suite_filter_separates_pure_kotlin_from_mixed_tests() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("pure.kt"),
            "fun f(): Int = <!TYPE_MISMATCH!>\"a\"<!>\n",
        )
        .unwrap();
        fs::write(
            src.join("mixed.kt"),
            "// FILE: J.java\npublic class J {}\n// FILE: K.kt\nclass K : J()\n",
        )
        .unwrap();
        fs::write(
            src.join("js_only.kt"),
            "// TARGET_BACKEND: JS_IR\nfun js() {}\n",
        )
        .unwrap();

        let stdlib = fake_stdlib(dir.path());
        let (all, skipped_all) = stage_tests(
            std::slice::from_ref(&src),
            KotlinSuite::All,
            Shard::ALL,
            &dir.path().join("w_all"),
            &stdlib,
        )
        .unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(skipped_all, 1);

        let (kotlin, skipped_kt) = stage_tests(
            std::slice::from_ref(&src),
            KotlinSuite::Kotlin,
            Shard::ALL,
            &dir.path().join("w_kt"),
            &stdlib,
        )
        .unwrap();
        assert_eq!(kotlin.len(), 1);
        assert_eq!(skipped_kt, 2);
        assert!(!kotlin[0].bundle.is_mixed());

        let (mixed, skipped_mx) = stage_tests(
            &[src],
            KotlinSuite::Mixed,
            Shard::ALL,
            &dir.path().join("w_mx"),
            &stdlib,
        )
        .unwrap();
        assert_eq!(mixed.len(), 1);
        assert_eq!(skipped_mx, 2);
        assert!(mixed[0].bundle.is_mixed());
    }

    /// The shards of one suite run every matching test exactly once between
    /// them, and none counts another shard's tests as skipped.
    #[test]
    fn shards_partition_the_matching_tests() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        for i in 0..7 {
            fs::write(src.join(format!("t{i}.kt")), format!("fun f{i}() {{}}\n")).unwrap();
        }
        fs::write(
            src.join("js_only.kt"),
            "// TARGET_BACKEND: JS_IR\nfun js() {}\n",
        )
        .unwrap();
        let stdlib = fake_stdlib(dir.path());

        let mut seen = Vec::new();
        for k in 1..=3 {
            let shard: Shard = format!("{k}/3").parse().unwrap();
            let (tests, skipped) = stage_tests(
                std::slice::from_ref(&src),
                KotlinSuite::All,
                shard,
                &dir.path().join(format!("w{k}")),
                &stdlib,
            )
            .unwrap();
            assert_eq!(skipped, 1, "shard {shard}");
            seen.extend(tests.into_iter().map(|t| t.modules[0].files[0].0.clone()));
        }
        seen.sort();
        let expected: Vec<String> = (0..7).map(|i| format!("t{i}.kt")).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_shard_is_written_k_of_n() {
        assert_eq!("2/8".parse::<Shard>().unwrap().to_string(), "2/8");
        assert_eq!("1/1".parse::<Shard>().unwrap(), Shard::ALL);
        for bad in ["0/4", "5/4", "4", "a/b", "1/0"] {
            assert!(bad.parse::<Shard>().is_err(), "{bad}");
        }
    }

    #[test]
    fn staged_multimodule_bundle_records_deps_and_compiler_args() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "\
// LANGUAGE: +ContextParameters
// LANGUAGE_VERSION: 2.2
// MODULE: lib
// FILE: Lib.kt
class Lib
// MODULE: app(lib)
// FILE: App.kt
fun use(l: Lib) = l
";
        let bundle = parse_kotlin_testdata(raw, "multi.kt");
        let staged = stage_one_bundle(
            &dir.path().join("p"),
            "multi.kt",
            bundle,
            &fake_stdlib(dir.path()),
        )
        .unwrap();
        let config = vlie_project::load_project_config(&staged.project_dir)
            .unwrap()
            .unwrap();
        assert_eq!(config.modules.len(), 2);
        assert_eq!(config.modules[0].id, ":lib");
        assert_eq!(config.modules[1].id, ":app");
        assert_eq!(config.modules[1].module_deps.len(), 1);
        assert_eq!(config.modules[1].module_deps[0].id, ":lib");
        let compiler = config.modules[1].compiler.as_ref().unwrap();
        assert_eq!(compiler.kotlin_language_version.as_deref(), Some("2.2"));
        assert!(
            compiler
                .kotlin_compiler_args
                .iter()
                .any(|a| a == "-XXLanguage:+ContextParameters")
        );
    }

    /// A staged one-file test and stand-in tools that exit as scripted.
    #[cfg(unix)]
    struct Scripted {
        dir: tempfile::TempDir,
        test: StagedTest,
    }

    #[cfg(unix)]
    impl Scripted {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.kt");
            fs::write(&file, "fun f() {}\n").unwrap();
            let test = StagedTest {
                name: "diagnostics/a.kt".to_string(),
                project_dir: dir.path().to_path_buf(),
                bundle: parse_kotlin_testdata("fun f() {}\n", "a.kt"),
                modules: vec![StagedModule {
                    name: "main".to_string(),
                    deps: Vec::new(),
                    root: dir.path().to_path_buf(),
                    files: vec![("diagnostics/a.kt".to_string(), file, Language::Kotlin)],
                }],
            };
            Self { dir, test }
        }

        fn tool(&self, name: &str, body: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;

            let path = self.dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        /// A `kotlinc` that prints `stderr` (with `FILE` the staged file) and
        /// exits with `code`.
        fn kotlinc(&self, stderr: &str, code: i32) -> PathBuf {
            self.tool(
                "kotlinc",
                &format!("for a; do FILE=$a; done\ncat >&2 <<EOF\n{stderr}\nEOF\nexit {code}"),
            )
        }

        /// A `vlie` that prints `stdout` and exits with `code`.
        fn vlie(&self, stdout: &str, code: i32) -> PathBuf {
            self.tool("vlie", &format!("echo '{stdout}'\nexit {code}"))
        }

        fn compare(&self, kotlinc: &Path, vlie: &Path) -> report::Report {
            let compiler = run_kotlinc_test(kotlinc, &self.test);
            let analyzer = run_vlie_test(vlie, &self.test, &self.dir.path().join("stdlib.jar"));
            let runs = collect_runs(
                std::slice::from_ref(&self.test),
                vec![compiler],
                vec![analyzer],
            )
            .unwrap();
            let mut report = report::compare(
                &runs.file_names,
                &runs.compiler,
                &runs.vlie,
                &KeyMap::from_entries(&[], &[], &[]),
                BTreeMap::new(),
            );
            report.failed_runs = runs.failed;
            report
        }
    }

    #[cfg(unix)]
    const VLIE_ERROR: &str = r#"{"file":"a.kt","severity":"error","code":"K08001","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}"#;

    #[cfg(unix)]
    const KOTLINC_ERROR: &str = "$FILE:1:1: error: [TYPE_MISMATCH] mismatch";

    #[cfg(unix)]
    #[test]
    fn a_file_both_tools_accept_is_a_valid_agreeing_comparison() {
        let s = Scripted::new();
        let report = s.compare(&s.kotlinc("", 0), &s.vlie("", 0));
        assert!(report.failed_runs.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 1);
        assert_eq!(report.summary.acceptance_agree, 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_ordinary_compilation_error_is_a_valid_comparison() {
        let s = Scripted::new();
        let report = s.compare(&s.kotlinc(KOTLINC_ERROR, 1), &s.vlie(VLIE_ERROR, 1));
        assert!(report.failed_runs.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 0);
        assert_eq!(report.summary.acceptance_agree, 1);

        let missed = s.compare(&s.kotlinc(KOTLINC_ERROR, 1), &s.vlie("", 0));
        assert_eq!(missed.summary.acceptance_false_negative, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_compiler_crash_is_a_failed_run_not_an_accepted_file() {
        let s = Scripted::new();
        // The backend exception follows a parsed diagnostic and exits 2, as
        // on `javaInheritsPrivateKtClassDisabled.kt`.
        let report = s.compare(
            &s.kotlinc(
                "$FILE:1:1: warning: [UNUSED] w\nexception: backend failed",
                2,
            ),
            &s.vlie("", 0),
        );
        assert_eq!(report.failed_runs.len(), 1);
        assert_eq!(report.failed_runs[0].bundle, "diagnostics/a.kt");
        assert_eq!(report.failed_runs[0].tool, "kotlinc");
        assert!(report.failed_runs[0].reason.contains("status 2"));
        assert!(report.files.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 0);
        assert_eq!(report.summary.acceptance_agree, 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_compiler_error_exit_without_a_source_error_is_a_failed_run() {
        let s = Scripted::new();
        let report = s.compare(&s.kotlinc("error: bad option", 1), &s.vlie("", 0));
        assert_eq!(report.failed_runs.len(), 1);
        assert!(report.failed_runs[0].reason.contains("no source error"));
        assert!(report.files.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn an_analyzer_failure_is_a_failed_run_whatever_the_compiler_says() {
        let s = Scripted::new();
        let report = s.compare(&s.kotlinc("", 0), &s.vlie("", 101));
        assert_eq!(report.failed_runs.len(), 1);
        assert_eq!(report.failed_runs[0].tool, "vlie");
        assert!(report.failed_runs[0].reason.contains("status 101"));
        assert!(report.files.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 0);
    }

    #[cfg(unix)]
    #[test]
    fn both_tools_failing_names_both_runs() {
        let s = Scripted::new();
        let report = s.compare(&s.kotlinc("", 2), &s.vlie("", 2));
        let tools: Vec<_> = report.failed_runs.iter().map(|f| f.tool).collect();
        assert_eq!(tools, ["kotlinc", "vlie"]);
    }
}
