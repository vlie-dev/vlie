// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs `kotlinc` and `vlie check` on staged Kotlin compiler tests and decides
//! which runs hold a verdict (REQ-9701, REQ-9705).

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::Language;

use super::super::check_command;
use super::super::parse::{Level, ToolDiagnostic, parse_kotlinc_line, parse_vlie_line};
use super::super::report::FailedRun;
use super::super::test_dependencies::kotlinc_classpath;
use super::{StagedModule, StagedTest};

/// What one tool run on one staged test yields: the diagnostics it printed
/// and, when the run can't stand as that tool's verdict, why.
pub(super) struct ToolRun {
    pub(super) diagnostics: Vec<ToolDiagnostic>,
    pub(super) failure: Option<String>,
}

impl ToolRun {
    pub(super) fn failed(reason: String) -> Self {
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

/// One `kotlinc` invocation unit: either a single non-multiplatform module or
/// a connected component of modules linked by `refines` edges.
pub(super) struct CompilationUnit<'a> {
    pub(super) modules: Vec<&'a StagedModule>,
    pub(super) is_multiplatform: bool,
}

/// Partitions `modules` into `kotlinc` compilation units.
///
/// Modules linked by `refines` edges form one multiplatform compilation unit
/// compiled in a single `kotlinc -Xmulti-platform` invocation; modules without
/// `refines` edges each form a single-module unit. Units are ordered by their
/// highest declaration index so earlier `deps` and `friends` compile first.
pub(super) fn compilation_units(modules: &[StagedModule]) -> Vec<CompilationUnit<'_>> {
    let by_name: FxHashMap<&str, usize> = modules
        .iter()
        .enumerate()
        .map(|(idx, m)| (m.name.as_str(), idx))
        .collect();
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); modules.len()];
    for (idx, module) in modules.iter().enumerate() {
        for parent in &module.refines {
            if let Some(&parent_idx) = by_name.get(parent.as_str())
                && parent_idx != idx
            {
                adjacency[idx].push(parent_idx);
                adjacency[parent_idx].push(idx);
            }
        }
    }

    let mut visited = vec![false; modules.len()];
    let mut components: Vec<Vec<usize>> = Vec::new();
    for start in 0..modules.len() {
        if visited[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut component = Vec::new();
        visited[start] = true;
        while let Some(node) = stack.pop() {
            component.push(node);
            for &next in &adjacency[node] {
                if !visited[next] {
                    visited[next] = true;
                    stack.push(next);
                }
            }
        }
        component.sort_unstable();
        components.push(component);
    }
    components.sort_by_key(|c| c.last().copied().unwrap_or(0));

    components
        .into_iter()
        .map(|indices| {
            let unit_modules: Vec<&StagedModule> = indices.iter().map(|&i| &modules[i]).collect();
            let is_multiplatform =
                unit_modules.len() > 1 || unit_modules.iter().any(|m| !m.refines.is_empty());
            CompilationUnit {
                modules: unit_modules,
                is_multiplatform,
            }
        })
        .collect()
}

/// Outputs and Java-only source roots produced by earlier compilation units.
#[derive(Default)]
pub(super) struct PriorOutputs<'a> {
    /// Compiled class output directory per earlier module name.
    pub(super) classes: FxHashMap<&'a str, PathBuf>,
    /// Source root directory per earlier Java-only module name.
    pub(super) java_roots: FxHashMap<&'a str, PathBuf>,
}

/// Builds the `kotlinc` argument list for one [`CompilationUnit`].
pub(super) fn kotlinc_args_for_unit(
    test: &StagedTest,
    unit: &CompilationUnit<'_>,
    prior: &PriorOutputs<'_>,
    classes: &Path,
) -> Result<Vec<OsString>> {
    let mut args: Vec<OsString> = Vec::new();
    args.push(OsString::from("-Xrender-internal-diagnostic-names"));
    args.extend(
        test.bundle
            .directives
            .kotlinc_args()
            .into_iter()
            .map(OsString::from),
    );

    if unit.is_multiplatform {
        args.push(OsString::from("-Xmulti-platform"));
        let unit_names: FxHashSet<&str> = unit.modules.iter().map(|m| m.name.as_str()).collect();
        let fragments: Vec<&str> = unit.modules.iter().map(|m| m.name.as_str()).collect();
        args.push(OsString::from(format!(
            "-Xfragments={}",
            fragments.join(",")
        )));
        for module in &unit.modules {
            for parent in &module.refines {
                if parent != &module.name && unit_names.contains(parent.as_str()) {
                    args.push(OsString::from(format!(
                        "-Xfragment-refines={}:{parent}",
                        module.name
                    )));
                }
            }
            for (_, path, _) in &module.files {
                args.push(OsString::from(format!(
                    "-Xfragment-sources={}:{}",
                    module.name,
                    path.display()
                )));
            }
        }
    }

    let mut dep_paths: Vec<PathBuf> = Vec::new();
    let mut friend_paths: Vec<PathBuf> = Vec::new();
    let mut java_dep_roots: Vec<PathBuf> = Vec::new();
    for module in &unit.modules {
        for dep in module.deps.iter().chain(&module.friends) {
            if let Some(path) = prior.classes.get(dep.as_str())
                && !dep_paths.contains(path)
            {
                dep_paths.push(path.clone());
            }
            if let Some(root) = prior.java_roots.get(dep.as_str())
                && !java_dep_roots.contains(root)
            {
                java_dep_roots.push(root.clone());
            }
        }
        for friend in &module.friends {
            if let Some(path) = prior.classes.get(friend.as_str())
                && !friend_paths.contains(path)
            {
                friend_paths.push(path.clone());
            }
        }
    }

    let classpath = kotlinc_classpath(test.annotations.as_deref(), &dep_paths);
    if !classpath.is_empty() {
        let joined =
            std::env::join_paths(&classpath).context("joining module classpath for kotlinc")?;
        args.push(OsString::from("-cp"));
        args.push(joined);
    }
    if !friend_paths.is_empty() {
        let friends: Vec<String> = friend_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        args.push(OsString::from(format!(
            "-Xfriend-paths={}",
            friends.join(",")
        )));
    }
    for root in &java_dep_roots {
        args.push(OsString::from(format!(
            "-Xjava-source-roots={}",
            root.display()
        )));
    }

    args.push(OsString::from("-d"));
    args.push(classes.as_os_str().to_os_string());
    for module in &unit.modules {
        for (_, path, _) in &module.files {
            args.push(path.as_os_str().to_os_string());
        }
    }
    Ok(args)
}

/// Compiles every module of `test` with `kotlinc` in dependency order, passing
/// both `.kt` and `.java` files of each module so `kotlinc` checks mixed
/// Java+Kotlin tests against Java declarations. Modules connected by `refines`
/// edges compile in one `-Xmulti-platform` invocation.
///
/// The compiler's verdict stands only when it exits `0`, or exits `1` after
/// printing an error on a staged source file. Any other exit, such as `2` for
/// an internal error, or an error exit with no source diagnostic, is a failed
/// run that holds no verdict.
pub(super) fn run_kotlinc_test(kotlinc: &Path, test: &StagedTest) -> Result<ToolRun> {
    let mut diagnostics = Vec::new();
    let mut prior = PriorOutputs::default();
    let units = compilation_units(&test.modules);

    for (idx, unit) in units.iter().enumerate() {
        let has_kt = unit
            .modules
            .iter()
            .flat_map(|m| m.files.iter())
            .any(|(_, _, l)| *l == Language::Kotlin);
        if !has_kt {
            let has_java = unit
                .modules
                .iter()
                .flat_map(|m| m.files.iter())
                .any(|(_, _, l)| *l == Language::Java);
            if has_java {
                for module in &unit.modules {
                    prior
                        .java_roots
                        .insert(module.name.as_str(), module.root.clone());
                }
            }
            continue;
        }
        let classes = test.project_dir.join("classes").join(format!("m{idx}"));
        fs::create_dir_all(&classes)?;

        let args = kotlinc_args_for_unit(test, unit, &prior, &classes)?;
        let output = Command::new(kotlinc)
            .args(&args)
            .output()
            .context("running kotlinc — is it on PATH?")?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut source_error = false;
        for line in stderr.lines() {
            if let Some(mut diagnostic) = parse_kotlinc_line(line)
                && let Some((report_name, _, lang)) = find_staged_file(
                    unit.modules.iter().flat_map(|m| m.files.iter()),
                    &diagnostic.file,
                )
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
        for module in &unit.modules {
            prior.classes.insert(module.name.as_str(), classes.clone());
        }
    }

    Ok(ToolRun {
        diagnostics,
        failure: None,
    })
}

/// Checks `test` with `vlie check`. Its verdict stands only when it exits `0`
/// (no error) or `1` (errors reported); any other exit is a failed run.
pub(super) fn run_vlie_test(vlie: &Path, test: &StagedTest, stdlib_jar: &Path) -> Result<ToolRun> {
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
            && let Some((report_name, _, lang)) = find_staged_file(
                test.modules.iter().flat_map(|m| m.files.iter()),
                &diagnostic.file,
            )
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
pub(super) struct ValidRuns {
    /// The Kotlin files of the valid comparisons: the acceptance denominator.
    pub(super) file_names: Vec<String>,
    pub(super) compiler: Vec<ToolDiagnostic>,
    pub(super) vlie: Vec<ToolDiagnostic>,
    pub(super) failed: Vec<FailedRun>,
}

/// Pairs each test's `kotlinc` and `vlie` runs. A run that couldn't start or
/// be read counts as a failed run, so one bundle's invocation error never
/// loses the comparisons the other bundles completed. A test whose either run
/// failed is no comparison: neither tool's output, nor its files, enter a
/// figure, and every failed run is named with its bundle and reason.
pub(super) fn collect_runs(
    tests: &[StagedTest],
    compiler_runs: Vec<Result<ToolRun>>,
    vlie_runs: Vec<Result<ToolRun>>,
) -> ValidRuns {
    let mut valid = ValidRuns {
        file_names: Vec::new(),
        compiler: Vec::new(),
        vlie: Vec::new(),
        failed: Vec::new(),
    };
    for ((test, compiler), vlie) in tests.iter().zip(compiler_runs).zip(vlie_runs) {
        let compiler = compiler.unwrap_or_else(|e| ToolRun::failed(format!("{e:#}")));
        let vlie = vlie.unwrap_or_else(|e| ToolRun::failed(format!("{e:#}")));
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
    valid
}

/// The one staged file a tool printed `printed` for, or `None` when the path
/// names no staged file or more than one. The path matches by whole
/// components, so `a.kt` never names `ba.kt`, and a path two files share
/// establishes no source identity.
fn find_staged_file<'a>(
    files: impl Iterator<Item = &'a (String, PathBuf, Language)>,
    printed: &str,
) -> Option<&'a (String, PathBuf, Language)> {
    let printed = normal_components(Path::new(&printed.replace('\\', "/")));
    if printed.is_empty() {
        return None;
    }
    let mut found = None;
    for file in files {
        let staged = normal_components(Path::new(&file.1.to_string_lossy().replace('\\', "/")));
        if staged.ends_with(&printed) {
            if found.is_some() {
                return None;
            }
            found = Some(file);
        }
    }
    found
}

fn normal_components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
