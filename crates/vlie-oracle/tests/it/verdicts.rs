// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! REQ-9701: only a run that ended with a verdict enters a figure. A tool
//! that crashed, stopped before the sources or printed what can't be read
//! gives none, and the report says so in every mode. The JDK and `vlie` are
//! stand-in scripts, because the reference tools don't crash on request.

#![cfg(unix)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::{Value, json};

use crate::stand_in::{self, StandIn};

/// The verdict helper's line that says javac judged the files.
const JUDGED: &str = r"printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n' -";

/// Sets `$sources` to the files a javac run compiles, given as arguments or
/// in an argument file.
const SOURCES: &str = r#"sources=
for a; do case $a in
@*) sources="$sources $(tr -d '"' < "${a#@}")";;
*.java) sources="$sources $a";;
esac; done"#;

/// A `vlie` body that prints one error on line 1 of `file`.
fn vlie_error(file: &str) -> String {
    let line = json!({
        "file": file, "severity": "error", "code": "J08001",
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
    });
    format!("echo '{line}'")
}

/// Writes each `(path, text)` under `dir`.
fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().expect("a file has a directory"))
            .expect("create the file's directory");
        fs::write(path, text).expect("write the file");
    }
}

fn read(path: &Path, output: &Output) -> Value {
    let bytes = fs::read(path).unwrap_or_else(|error| {
        panic!(
            "no report: {error}\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    serde_json::from_slice(&bytes).expect("the report is JSON")
}

/// What each entry of the report's array `list` says in `field`.
fn each<'a>(report: &'a Value, list: &str, field: &str) -> Vec<&'a str> {
    let entries = report[list].as_array();
    entries
        .unwrap_or_else(|| panic!("no {list}: {report}"))
        .iter()
        .map(|entry| entry[field].as_str().expect("the field is text"))
        .collect()
}

fn compare_files(java: &str, vlie: &str, dir: &Path, args: &[&OsStr]) -> (Output, Value) {
    let out = dir.join("report.json");
    let output = StandIn { dir, java, vlie }.run(args, &out);
    let report = read(&out, &output);
    (output, report)
}

/// REQ-3767, REQ-5351: Vlie reads the compact form and reports flow errors
/// beside attribution errors, so javac runs in that form and to that stage.
#[test]
fn a_file_run_compiles_in_the_form_and_to_the_stage_vlie_reports() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("in/A.java", "class A {}\n")]);
    let log = dir.path().join("log");
    let java = format!("echo \"$*\" >> '{}'", log.display());
    let input = dir.path().join("in");
    compare_files(&java, "exit 0", dir.path(), &[input.as_os_str()]);

    let arguments = fs::read_to_string(log).unwrap();
    for flag in ["-Xdiags:compact", "-XDshould-stop.ifError=FLOW"] {
        assert!(arguments.contains(flag), "no {flag} in {arguments}");
    }
}

/// REQ-9746: a module of the generated project is one input, so javac reads
/// that input's files, same-named ones included, and no other input's.
#[test]
fn files_of_one_input_compile_together_and_those_of_two_apart() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[
            ("a/p/T.java", "package p; class T { q.U u; }\n"),
            ("a/q/T.java", "package q; class T {}\n"),
            ("a/q/U.java", "package q; public class U {}\n"),
            ("b/T.java", "class T {}\n"),
        ],
    );
    let log = dir.path().join("log");
    let java = format!(
        "{SOURCES}\necho $sources >> '{}'\n\
         for a in $sources; do case $a in */q/T.java)\n\
         echo \"$a:1:1: compiler.err.prob.found.req: (compiler.misc.x)\" >&2; exit 1;;\n\
         esac; done",
        log.display()
    );
    let (_, report) = compare_files(
        &java,
        "exit 0",
        dir.path(),
        &[
            dir.path().join("a").as_os_str(),
            dir.path().join("b").as_os_str(),
        ],
    );

    let mut runs: Vec<usize> = fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(|line| line.split_whitespace().count())
        .collect();
    runs.sort_unstable();
    assert_eq!(runs, [1, 3], "one run per input");
    assert_eq!(each(&report, "lines", "file"), ["0/q/T.java"]);
}

/// An error exit with only a warning printed is no acceptance, and one
/// file's failed run costs no other file its comparison.
#[test]
fn a_compiler_run_without_a_verdict_leaves_only_its_files_out() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[("in/A.java", "class A {}\n"), ("in/B.java", "class B {}\n")],
    );
    let java = format!(
        "{SOURCES}\nfor a in $sources; do case $a in */A.java)\n\
         echo \"$a:1:1: compiler.warn.raw.class.use: x\" >&2; exit 1;;\n\
         esac; done"
    );
    let (output, report) = compare_files(
        &java,
        &vlie_error("src/A.java"),
        dir.path(),
        &[OsStr::new("--isolate"), dir.path().join("in").as_os_str()],
    );

    assert!(output.status.success());
    assert_eq!(each(&report, "failed_runs", "bundle"), ["A.java"]);
    assert_eq!(each(&report, "failed_runs", "tool"), ["javac"]);
    assert_eq!(each(&report, "files", "file"), ["B.java"]);
    assert_eq!(report["summary"]["acceptance_false_positive"], 0);
}

/// A line cut short is a diagnostic lost, so the run that printed it holds
/// no verdict.
#[test]
fn a_vlie_line_that_cannot_be_read_fails_the_run() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[("in/A.java", "class A {}\n"), ("in/B.java", "class B {}\n")],
    );
    let vlie = r#"[ -f src/A.java ] && echo '{"file":"src/A.java","seve'; exit 0"#;
    let (_, report) = compare_files(
        "exit 0",
        vlie,
        dir.path(),
        &[OsStr::new("--isolate"), dir.path().join("in").as_os_str()],
    );

    assert_eq!(each(&report, "failed_runs", "tool"), ["vlie"]);
    assert_eq!(each(&report, "files", "file"), ["B.java"]);
}

/// A run in which no comparison holds a verdict measured nothing, so it
/// ends in an error, with the failed runs in its report.
#[test]
fn a_comparison_whose_every_run_failed_exits_with_an_error() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("in/A.java", "class A {}\n")]);
    let (output, report) = compare_files(
        "kill -9 $$",
        "exit 0",
        dir.path(),
        &[dir.path().join("in").as_os_str()],
    );

    assert!(!output.status.success());
    let reasons = each(&report, "failed_runs", "reason");
    assert!(reasons[0].contains("signal"), "{reasons:?}");
}

/// A diagnostic that names no compared file pairs with nothing, so the
/// report counts it by key instead of losing it.
#[test]
fn a_diagnostic_of_no_compared_file_is_counted_by_key() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("in/A.java", "class A {}\n")]);
    let java = "echo '- compiler.warn.option.obsolete.source: 8' >&2\n\
         echo '/lib/X.class:-:-: compiler.warn.annotation.method.not.found: a, b' >&2";
    let (_, report) = compare_files(
        java,
        &format!("{}; exit 1", vlie_error("elsewhere/B.java")),
        dir.path(),
        &[dir.path().join("in").as_os_str()],
    );

    assert_eq!(
        report["unplaced"],
        json!({
            "compiler": {
                "compiler.warn.annotation.method.not.found": 1,
                "compiler.warn.option.obsolete.source": 1,
            },
            "vlie": {"J08001": 1},
        })
    );
    assert_eq!(report["lines"], json!([]));
}

/// What a tool says of no file about inputs the other tool judged nothing of
/// is no finding of the comparison.
#[test]
fn an_unplaced_diagnostic_of_a_run_without_a_counterpart_is_not_counted() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        &[("in/A.java", "class A {}\n"), ("in/B.java", "class B {}\n")],
    );
    let java = format!(
        "{SOURCES}\nfor a in $sources; do case $a in */A.java) kill -9 $$;; esac; done\n\
         echo '- compiler.warn.option.obsolete.source: 8' >&2"
    );
    let vlie = format!(
        "[ -f src/A.java ] || exit 0; {}; exit 1",
        vlie_error("elsewhere/C.java")
    );
    let (_, report) = compare_files(
        &java,
        &vlie,
        dir.path(),
        &[OsStr::new("--isolate"), dir.path().join("in").as_os_str()],
    );

    assert_eq!(each(&report, "files", "file"), ["B.java"]);
    assert_eq!(
        report["unplaced"],
        json!({"compiler": {"compiler.warn.option.obsolete.source": 1}, "vlie": {}})
    );
}

/// REQ-3771: a related location names its file as the comparison does, so it
/// answers javac's diagnostic there.
#[test]
fn a_related_location_answers_in_a_file_comparison() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("in/A.java", "class A {}\n")]);
    let java = format!(
        "{SOURCES}\nfor a in $sources; do\n\
         echo \"$a:1:1: compiler.warn.possible.this.escape\" >&2\n\
         echo \"$a:3:1: compiler.warn.possible.this.escape.location\" >&2\n\
         done"
    );
    let range = |line: u32| json!({"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}});
    let finding = json!({
        "file": "src/A.java", "severity": "warning", "code": "J24011", "range": range(0),
        "relatedInformation": [{"file": "src/A.java", "range": range(2)}],
    });
    let (_, report) = compare_files(
        &java,
        &format!("echo '{finding}'"),
        dir.path(),
        &[dir.path().join("in").as_os_str()],
    );

    assert_eq!(report["summary"]["code_match"], 2, "{}", report["lines"]);
}

/// Vlie reads the platform javac compiles against, and never replaces the
/// model that the javac runs were planned from.
#[test]
fn vlie_checks_the_model_and_the_jdk_of_the_javac_runs() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("in/A.java", "class A {}\n")]);
    let log = dir.path().join("log");
    let vlie = format!("echo \"$JAVA_HOME $*\" >> '{}'", log.display());
    let input = dir.path().join("in");
    compare_files("exit 0", &vlie, dir.path(), &[input.as_os_str()]);
    let project = project(dir.path(), &[(":app", &[])]);
    compare_project(dir.path(), &project, "exit 0", &vlie);

    let checks = fs::read_to_string(log).unwrap();
    assert_eq!(checks.lines().count(), 3, "{checks}");
    let jdk = dir.path().join("jdk").display().to_string();
    for check in checks.lines() {
        assert!(check.starts_with(&format!("{jdk} check ")), "{check}");
        assert!(check.contains(" --no-sync "), "{check}");
    }
}

/// A synced project with one module per `(id, compiler arguments)`, whose
/// source is `<id without its colon>/A.java`.
fn project(dir: &Path, modules: &[(&str, &[&str])]) -> PathBuf {
    let project = dir.join("project");
    let modules: Vec<Value> = modules
        .iter()
        .map(|(id, args)| {
            let root = id.trim_start_matches(':');
            write(&project, &[(&format!("{root}/A.java"), "class A {}\n")]);
            json!({
                "id": id,
                "source_roots": [{"path": root, "kind": "source", "language": "java"}],
                "compiler": {"java_compiler_args": args},
                "compilations": [{"name": "main", "source_roots": [root], "scopes": ["compile"]}],
            })
        })
        .collect();
    let model = json!({"version": 2, "modules": modules}).to_string();
    write(&project, &[(".vlie/project.json", &model)]);
    project
}

fn compare_project(dir: &Path, project: &Path, java: &str, vlie: &str) -> (Output, Value) {
    let out = dir.join("reports");
    let args = [OsStr::new("--project"), project.as_os_str()];
    let output = StandIn { dir, java, vlie }.run(&args, &out);
    let report = read(&out.join("project/default/report.json"), &output);
    (output, report)
}

#[test]
fn a_failed_vlie_run_is_no_project_comparison() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(dir.path(), &[(":app", &[])]);
    let out = dir.path().join("reports");
    let tools = StandIn {
        dir: dir.path(),
        java: "exit 0",
        vlie: "echo 'analysis panicked' >&2; exit 101",
    };
    let output = tools.run(&[OsStr::new("--project"), project.as_os_str()], &out);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("status 101"), "{stderr}");
}

/// javac judged nothing in a run it failed, so Vlie's diagnostic there is no
/// Vlie-only line and the run's file no agreement.
#[test]
fn a_failed_javac_run_leaves_its_files_out_of_every_figure() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(dir.path(), &[(":good", &[]), (":bad", &[])]);
    // The comparison names a file by its canonical path.
    let bad = fs::canonicalize(&project).unwrap().join("bad/A.java");
    let bad = bad.display().to_string();
    let (_, report) = compare_project(
        dir.path(),
        &project,
        "case \"$*\" in *bad*) echo 'error: invalid flag' >&2; exit 2;; esac",
        &vlie_error(&bad),
    );

    assert_eq!(
        report["failed_runs"][":bad:main"],
        json!(["error: invalid flag"])
    );
    let files = each(&report["report"], "files", "file");
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].ends_with("good/A.java"));
    assert_eq!(report["report"]["summary"]["position_vlie_only"], 0);
    assert_eq!(report["report"]["unplaced"]["vlie"], json!({}));
}

/// A JVM that can't load the launcher exits 1, as javac does for an error.
#[test]
fn an_error_exit_without_an_error_is_a_failed_project_run() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(dir.path(), &[(":good", &[]), (":bad", &[])]);
    let (_, report) = compare_project(
        dir.path(),
        &project,
        "case \"$*\" in *bad*)\n\
         echo 'Error: Could not find or load main class' >&2; exit 1;; esac",
        "exit 0",
    );

    let reason = report["failed_runs"][":bad:main"].to_string();
    assert!(
        reason.contains("Could not find or load main class"),
        "{reason}"
    );
}

/// javac counts each warning for `-Werror`, one of a class file included.
#[test]
fn a_class_file_warning_counts_for_werror() {
    let dir = tempfile::tempdir().unwrap();
    let project = project(dir.path(), &[(":app", &["-Werror"])]);
    let (_, report) = compare_project(
        dir.path(),
        &project,
        "echo 'X.class:-:-: compiler.warn.annotation.method.not.found: a, b' >&2",
        "exit 0",
    );

    let lines = &report["report"]["lines"];
    assert_eq!(lines[0]["file"], "<module :app>");
    assert_eq!(
        lines[0]["compiler"][0]["key"],
        "compiler.err.warnings.and.werror"
    );
}

/// A project's reports are named after its directory, so the second of two
/// that share one would erase the first's.
#[test]
fn two_projects_of_one_name_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let first = project(&dir.path().join("x"), &[(":app", &[])]);
    let second = project(&dir.path().join("y"), &[(":app", &[])]);
    let out = dir.path().join("reports");
    let tools = StandIn {
        dir: dir.path(),
        java: "exit 0",
        vlie: "exit 0",
    };
    let args = [
        OsStr::new("--project"),
        first.as_os_str(),
        second.as_os_str(),
    ];
    let output = tools.run(&args, &out);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("`project`"), "{stderr}");
}

fn compare_examples(dir: &Path, java: &str, vlie: &str) -> (Output, Value) {
    let out = dir.join("report.json");
    let examples = dir.join("examples");
    let args = [OsStr::new("--javac-examples"), examples.as_os_str()];
    let output = StandIn { dir, java, vlie }.run(&args, &out);
    let report = read(&out, &output);
    (output, report)
}

/// Each example whose tool left no verdict is a failed run and moves no
/// tally, whatever the other tool reported on it.
#[test]
fn a_failed_example_run_enters_no_tally() {
    let dir = tempfile::tempdir().unwrap();
    let header = "// key: compiler.err.already.defined\nclass A {}\n";
    let names = ["cut", "good", "helper", "javac", "untrailed", "vlie"];
    for name in names {
        write(dir.path(), &[(&format!("examples/{name}/A.java"), header)]);
    }
    let error = r#"printf '%s\t2\t1\tERROR\tcompiler.err.already.defined\t-\t-\n' "$PWD/A.java""#;
    // javac exits a crash as it exits an error, and the helper reports a
    // compilation that failed with no diagnostic, its trace on stderr.
    let java = format!(
        r#"case "$PWD" in
*/helper/src) echo 'verdict startup failed' >&2; exit 1;;
*/javac/src) echo 'java.lang.NullPointerException' >&2
  echo '	at com.sun.tools.javac.comp.Attr.visitApply(Attr.java:1)' >&2
  printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n' -; exit 0;;
*/untrailed/src) {error}; exit 0;;
*/cut/src) printf '%s\t2\t1\tERR' "$PWD/A.java"; echo; {JUDGED}; exit 0;;
esac
{error}
{JUDGED}"#
    );
    let vlie = format!(
        "case \"$PWD\" in */vlie) echo 'analysis panicked' >&2; exit 101;; esac\n{}; exit 1",
        vlie_error("src/A.java")
    );
    let (output, report) = compare_examples(dir.path(), &java, &vlie);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        each(&report, "failed_runs", "bundle"),
        ["cut", "helper", "javac", "untrailed", "vlie"]
    );
    assert_eq!(
        each(&report, "failed_runs", "tool"),
        ["javac", "javac", "javac", "javac", "vlie"]
    );
    assert_eq!(
        report["keys"]["already.defined"]["examples"],
        json!(["good"])
    );
    assert_eq!(report["vlie_only"], json!({"J08001": 1}));
    assert_eq!(each(&report, "results", "name"), ["good"]);
}

/// An empty input compares nothing, so it is an error in this mode as in
/// the others.
#[test]
fn an_examples_directory_without_examples_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("examples")).unwrap();
    let out = dir.path().join("report.json");
    let examples = dir.path().join("examples");
    let tools = StandIn {
        dir: dir.path(),
        java: JUDGED,
        vlie: "exit 0",
    };
    let output = tools.run(
        &[OsStr::new("--javac-examples"), examples.as_os_str()],
        &out,
    );

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no example"), "{stderr}");
}

/// javac prints 100 errors by default, which would leave Vlie's later ones
/// unpaired.
#[test]
fn an_example_compiles_without_javacs_diagnostic_cap() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), &[("examples/A.java", "class A {}\n")]);
    let log = dir.path().join("log");
    let java = format!("echo \"$*\" >> '{}'\n{JUDGED}", log.display());
    compare_examples(dir.path(), &java, "exit 0");

    let arguments = fs::read_to_string(log).unwrap();
    for flag in ["-Xmaxerrs 1000000", "-Xmaxwarns 1000000"] {
        assert!(arguments.contains(flag), "no {flag} in {arguments}");
    }
}

/// Records the verdict of a fixture whose header says `header`, with `java`
/// as the body of the JDK's launcher.
fn record_verdict(dir: &Path, header: &str, java: &str) -> (Output, String) {
    let fixture = dir.join("A.java");
    fs::write(&fixture, format!("{header}class A {{}}\n")).expect("write the fixture");
    let launcher = dir.join("java");
    let version = stand_in::javac_version();
    let body = format!(
        "#!/bin/sh\ncase \"$*\" in\n\
         -version) echo 'openjdk version \"{version}\"' >&2; exit 0;;\n\
         *--vlie-types-only*) echo VLIE_TYPES_COMPLETE; exit 0;;\n\
         esac\n{java}\n"
    );
    vlie_test_support::write_executable(&launcher, body).expect("write the launcher");
    let output = std::process::Command::new(stand_in::oracle_bin())
        .arg("verdict")
        .arg("--java")
        .arg(launcher)
        .arg(&fixture)
        .output()
        .expect("run the oracle");
    let recorded = fs::read_to_string(fixture).expect("read the fixture");
    (output, recorded)
}

/// javac's compiler interface returns `false` for a crash, with the trace on
/// stderr and no error among the diagnostics, which is no acceptance.
#[test]
fn a_javac_crash_records_no_verdict() {
    let unjudged = "-\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n";
    let trace = "java.lang.AssertionError\n\tat com.sun.tools.javac.jvm.Gen.genDef(Gen.java:1)\n";
    // A run of its own, which an option asks for.
    let alone = format!("printf '%s' '{trace}' >&2\nprintf '%s' '{unjudged}'");
    // A pooled JVM's framed replies: the status, then each stream's length
    // and bytes, for the diagnostics and for the types.
    let frame = |text: &str| {
        let mut octal = String::new();
        for byte in u32::try_from(text.len())
            .unwrap()
            .to_be_bytes()
            .iter()
            .chain(text.as_bytes())
        {
            octal.push_str(&format!("\\{byte:03o}"));
        }
        octal
    };
    let pooled = format!(
        "printf '\\001{}{}\\001{}{}'\ncat > /dev/null",
        frame(unjudged),
        frame(trace),
        frame("VLIE_TYPES_COMPLETE\n"),
        frame("")
    );
    for (header, java) in [("//! options: -nowarn\n", alone), ("", pooled)] {
        let dir = tempfile::tempdir().unwrap();
        let (output, fixture) = record_verdict(dir.path(), header, &java);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{fixture}");
        assert!(stderr.contains("java.lang.AssertionError"), "{stderr}");
        assert!(!fixture.contains("verdict:"), "{fixture}");
    }
}
