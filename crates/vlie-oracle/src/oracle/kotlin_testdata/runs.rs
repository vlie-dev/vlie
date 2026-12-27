// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs `kotlinc` and `vlie check` on staged Kotlin compiler tests and decides
//! which runs hold a verdict (REQ-9701, REQ-9705).

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use vlie_common::Language;

use super::super::check_command;
use super::super::parse::{Level, ToolDiagnostic, parse_kotlinc_line, parse_vlie_line};
use super::super::report::FailedRun;
use super::super::test_dependencies::kotlinc_classpath;
use super::StagedTest;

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

/// Compiles every module of `test` with `kotlinc` in dependency order, passing
/// both `.kt` and `.java` files of each module so `kotlinc` checks mixed
/// Java+Kotlin tests against Java declarations.
///
/// The compiler's verdict stands only when it exits `0`, or exits `1` after
/// printing an error on a staged source file. Any other exit, such as `2` for
/// an internal error, or an error exit with no source diagnostic, is a failed
/// run that holds no verdict.
pub(super) fn run_kotlinc_test(kotlinc: &Path, test: &StagedTest) -> Result<ToolRun> {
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
        let classpath = kotlinc_classpath(test.annotations.as_deref(), &dep_paths);
        if !classpath.is_empty() {
            let joined =
                std::env::join_paths(&classpath).context("joining module classpath for kotlinc")?;
            command.arg("-cp").arg(&joined);
        }
        if !dep_paths.is_empty() {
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
                && let Some((report_name, _, lang)) =
                    find_staged_file(module.files.iter(), &diagnostic.file)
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
mod tests {
    use std::collections::BTreeMap;

    use vlie_common::parse_kotlin_testdata;

    use super::super::super::keymap::KeyMap;
    use super::super::super::report;
    use super::super::StagedModule;
    use super::*;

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
            annotations: None,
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
    fn a_printed_path_names_a_staged_file_by_whole_components_only() {
        let file =
            |name: &str, path: &str| (name.to_string(), PathBuf::from(path), Language::Kotlin);
        let files = [file("a", "/w/src/m0/a.kt"), file("ba", "/w/src/m0/ba.kt")];
        let found = |printed: &str| find_staged_file(files.iter(), printed).map(|f| f.0.as_str());
        assert_eq!(found("/w/src/m0/a.kt"), Some("a"));
        assert_eq!(found("src/m0/ba.kt"), Some("ba"));
        assert_eq!(found("./a.kt"), Some("a"));
        assert_eq!(found("a.kt"), Some("a"));
        assert_eq!(found("c.kt"), None);
        assert_eq!(found("m0"), None);
        assert_eq!(found(""), None);

        let twins = [file("x", "/w/x/a.kt"), file("y", "/w/y/a.kt")];
        assert_eq!(find_staged_file(twins.iter(), "a.kt"), None);
        assert_eq!(
            find_staged_file(twins.iter(), "y/a.kt").map(|f| f.0.as_str()),
            Some("y")
        );
    }

    /// Staged one-file bundles with stand-in `kotlinc` and `vlie` tools that
    /// exit as scripted.
    #[cfg(unix)]
    struct Scripted {
        dir: tempfile::TempDir,
        tests: Vec<StagedTest>,
        kotlinc: Vec<PathBuf>,
        vlie: Vec<PathBuf>,
    }

    /// A `kotlinc` body that prints `stderr`, with `$FILE` the last argument,
    /// and exits with `code`.
    #[cfg(unix)]
    fn kotlinc_says(stderr: &str, code: i32) -> String {
        format!("for a; do FILE=$a; done\ncat >&2 <<EOF\n{stderr}\nEOF\nexit {code}")
    }

    #[cfg(unix)]
    const KOTLINC_ERROR: &str = "$FILE:1:1: error: [TYPE_MISMATCH] mismatch";

    /// A `vlie` body that prints one error on `file` and exits with `code`.
    #[cfg(unix)]
    fn vlie_says(file: &str, code: i32) -> String {
        format!(
            r#"echo '{{"file":"{file}","severity":"error","code":"K08001","range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":1}}}}}}'
exit {code}"#
        )
    }

    #[cfg(unix)]
    impl Scripted {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                tests: Vec::new(),
                kotlinc: Vec::new(),
                vlie: Vec::new(),
            }
        }

        fn tool(dir: &Path, name: &str, body: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;

            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        /// Stages bundle `name` with one Kotlin file per module, each module
        /// depending on the one before, and the given tool bodies.
        fn bundle(&mut self, name: &str, files: &[&str], kotlinc: &str, vlie: &str) {
            let project_dir = self.dir.path().join(name);
            fs::create_dir_all(&project_dir).unwrap();
            let modules = files
                .iter()
                .enumerate()
                .map(|(idx, file)| StagedModule {
                    name: format!("m{idx}"),
                    deps: idx
                        .checked_sub(1)
                        .map(|p| format!("m{p}"))
                        .into_iter()
                        .collect(),
                    root: project_dir.clone(),
                    files: vec![(
                        format!("{name}/{file}"),
                        project_dir.join(format!("m{idx}")).join(file),
                        Language::Kotlin,
                    )],
                })
                .collect();
            self.tests.push(StagedTest {
                name: name.to_string(),
                bundle: parse_kotlin_testdata("fun f() {}\n", files[0]),
                modules,
                project_dir: project_dir.clone(),
                annotations: None,
            });
            self.kotlinc.push(if kotlinc.is_empty() {
                project_dir.join("no-such-kotlinc")
            } else {
                Self::tool(&project_dir, "kotlinc", kotlinc)
            });
            self.vlie.push(Self::tool(&project_dir, "vlie", vlie));
        }

        fn compare(&self) -> report::Report {
            let jar = self.dir.path().join("stdlib.jar");
            let compiler = (self.tests.iter().zip(&self.kotlinc))
                .map(|(test, tool)| run_kotlinc_test(tool, test))
                .collect();
            let analyzer = (self.tests.iter().zip(&self.vlie))
                .map(|(test, tool)| run_vlie_test(tool, test, &jar))
                .collect();
            let runs = collect_runs(&self.tests, compiler, analyzer);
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
    #[test]
    fn a_file_both_tools_accept_is_a_valid_agreeing_comparison() {
        let mut s = Scripted::new();
        s.bundle("ok", &["a.kt"], &kotlinc_says("", 0), "exit 0");
        let report = s.compare();
        assert!(report.failed_runs.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 1);
        assert_eq!(report.summary.acceptance_agree, 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_ordinary_compilation_error_is_a_valid_comparison() {
        let mut s = Scripted::new();
        s.bundle(
            "both",
            &["a.kt"],
            &kotlinc_says(KOTLINC_ERROR, 1),
            &vlie_says("a.kt", 1),
        );
        s.bundle(
            "missed",
            &["a.kt"],
            &kotlinc_says(KOTLINC_ERROR, 1),
            "exit 0",
        );
        let report = s.compare();
        assert!(report.failed_runs.is_empty());
        assert_eq!(report.summary.files_compiler_accepts, 0);
        assert_eq!(report.summary.acceptance_agree, 1);
        assert_eq!(report.summary.acceptance_false_negative, 1);
    }

    #[cfg(unix)]
    #[test]
    fn failed_runs_enter_no_figure_beside_the_valid_comparisons() {
        let mut s = Scripted::new();
        // Valid: both accept, and both reject.
        s.bundle("accepted", &["a.kt"], &kotlinc_says("", 0), "exit 0");
        s.bundle(
            "rejected",
            &["a.kt"],
            &kotlinc_says(KOTLINC_ERROR, 1),
            &vlie_says("a.kt", 1),
        );
        // A valid compiler error, but the analyzer crashed after printing one.
        s.bundle(
            "analyzer-crash",
            &["a.kt"],
            &kotlinc_says(KOTLINC_ERROR, 1),
            &vlie_says("a.kt", 101),
        );
        // A crashed compiler with a valid analyzer diagnostic, which follows a
        // parsed diagnostic as on `javaInheritsPrivateKtClassDisabled.kt`.
        s.bundle(
            "compiler-crash",
            &["a.kt"],
            &kotlinc_says(&format!("{KOTLINC_ERROR}\nexception: backend failed"), 2),
            &vlie_says("a.kt", 1),
        );
        // The second module crashes after the first emitted an error.
        s.bundle(
            "late-crash",
            &["a.kt", "b.kt"],
            &format!(
                "case \"$*\" in */classes/m1*) echo 'backend exception' >&2; exit 2;; esac\n{}",
                kotlinc_says(KOTLINC_ERROR, 1)
            ),
            &vlie_says("a.kt", 1),
        );
        s.bundle("killed", &["a.kt"], "kill -9 $$", "exit 0");
        // An error exit holding only a warning has no source error.
        s.bundle(
            "warning-only",
            &["a.kt"],
            &kotlinc_says("$FILE:1:1: warning: [UNUSED_VARIABLE] unused", 1),
            &vlie_says("a.kt", 1),
        );
        // An error naming an unrelated source is no source error either.
        s.bundle(
            "unrelated",
            &["ba.kt"],
            &kotlinc_says("a.kt:1:1: error: [TYPE_MISMATCH] m", 1),
            "exit 0",
        );
        // The compiler didn't start.
        s.bundle("not-started", &["a.kt"], "", "exit 0");

        let report = s.compare();

        let failed: Vec<_> = report
            .failed_runs
            .iter()
            .map(|f| (f.bundle.as_str(), f.tool))
            .collect();
        assert_eq!(
            failed,
            [
                ("analyzer-crash", "vlie"),
                ("compiler-crash", "kotlinc"),
                ("late-crash", "kotlinc"),
                ("killed", "kotlinc"),
                ("warning-only", "kotlinc"),
                ("unrelated", "kotlinc"),
                ("not-started", "kotlinc"),
            ]
        );
        let reasons: Vec<&str> = report
            .failed_runs
            .iter()
            .map(|f| f.reason.as_str())
            .collect();
        assert!(reasons[0].contains("status 101"));
        assert!(reasons[1].contains("status 2"));
        assert!(reasons[2].contains("status 2") && reasons[2].contains("backend exception"));
        assert!(reasons[3].contains("signal"));
        assert!(reasons[4].contains("no source error"));
        assert!(reasons[5].contains("no source error"));
        assert!(reasons[6].contains("running kotlinc"));
        let json = serde_json::to_value(&report.failed_runs).unwrap();
        assert_eq!(json[0]["bundle"], "analyzer-crash");
        assert_eq!(json[0]["tool"], "vlie");

        // Only the two valid comparisons count, in every figure.
        let files: Vec<_> = report.files.iter().map(|f| f.file.as_str()).collect();
        assert_eq!(files, ["accepted/a.kt", "rejected/a.kt"]);
        let s = &report.summary;
        assert_eq!(s.files_compiler_accepts, 1);
        assert_eq!(s.acceptance_agree, 2);
        assert_eq!(s.acceptance_false_positive + s.acceptance_false_negative, 0);
        assert_eq!(s.position_paired, 1);
        assert_eq!(s.position_compiler_only, 0);
        assert_eq!(s.position_vlie_only, 0);
        assert_eq!(s.code_unmapped, 1);
        assert_eq!(s.code_match + s.code_differ, 0);
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].file, "rejected/a.kt");
        assert_eq!(report.unmapped_keys.get("TYPE_MISMATCH"), Some(&1));
        assert_eq!(report.unmapped_keys.len(), 1);
        assert!(report.vlie_only.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn both_tools_failing_names_both_runs() {
        let mut s = Scripted::new();
        s.bundle("both", &["a.kt"], &kotlinc_says("", 2), "exit 2");
        let report = s.compare();
        let tools: Vec<_> = report.failed_runs.iter().map(|f| f.tool).collect();
        assert_eq!(tools, ["kotlinc", "vlie"]);
        assert!(report.files.is_empty());
    }
}
