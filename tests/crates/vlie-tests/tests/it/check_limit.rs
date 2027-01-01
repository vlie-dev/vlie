// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --limit`: which diagnostics a report keeps, and what stderr
//! says about the rest.

use std::process::Output;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::smoke::{Watch, import_fix_project};

/// An empty project that reports no workspace warning, which would add to the
/// counts of a project without a model.
fn silent_workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join(".vlie.toml"),
        "[lint.rules]\nJ33061 = \"off\"\nJ33062 = \"off\"\n",
    )
    .expect("write config");
    dir
}

/// Forty files of two warnings and eight errors each: 320 errors and 80
/// warnings, 400 diagnostics in all. The errors alone exceed the default
/// limit, and each file's warnings print before its errors.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let write = |name: &str, text: &str| {
        std::fs::write(dir.path().join(name), text).expect("write source");
    };
    // The workspace warnings of a project without a model would add to the 400.
    write(
        ".vlie.toml",
        "[lint.rules]\nJ33061 = \"off\"\nJ33062 = \"off\"\n",
    );
    write("Types.kt", "class Consumer<in T>\nclass S\n");
    for file in 0..40 {
        let mut text = String::new();
        for function in 0..2 {
            text.push_str(&format!(
                "fun w{file}_{function}(): Consumer<in S>? = null\n"
            ));
        }
        for property in 0..8 {
            text.push_str(&format!("val e{file}_{property}: Boolean = 1\n"));
        }
        write(&format!("C{file:02}.kt"), &text);
    }
    dir
}

fn check(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    crate::vlie_command()
        .args(["check", "--all", "--no-sync"])
        .args(args)
        .arg("--project")
        .arg(dir.path())
        .env("VLIE_STORE", "0")
        .output()
        .expect("vlie runs")
}

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

/// The line that says what a limit left out, if `output`'s stderr has one.
fn summary(output: &Output) -> Option<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find(|line| line.contains("not shown"))
        .map(str::to_owned)
}

fn sarif_results(output: &Output) -> usize {
    let log: Value = serde_json::from_slice(&output.stdout).expect("a SARIF log");
    log["runs"][0]["results"].as_array().expect("results").len()
}

const SUMMARY_OF_350: &str =
    "vlie: 350 more diagnostics in 40 files not shown; pass --limit 0 or narrow the paths";

/// REQ-0727, REQ-0728, REQ-0730, REQ-0670: every format a person or an agent
/// reads lists the 50 most severe in report order, stderr counts the rest,
/// even under `--quiet`, and `--limit 0` lists them all.
#[test]
fn the_default_limit_keeps_the_most_severe_in_report_order() {
    let dir = project();
    let all = json_lines(&check(&dir, &["--format", "json", "--limit", "0"]));
    assert_eq!(all.len(), 400, "{:?}", all.first());
    let errors: Vec<&Value> = all.iter().filter(|d| d["severity"] == "error").collect();
    assert_eq!(errors.len(), 320);
    assert_eq!(
        all.iter().filter(|d| d["severity"] == "warning").count(),
        80
    );

    let output = check(&dir, &["--format", "json"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(json_lines(&output).iter().collect::<Vec<_>>(), errors[..50]);
    assert_eq!(summary(&output).as_deref(), Some(SUMMARY_OF_350));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("400 diagnostic(s) found."),
        "{output:?}"
    );

    for (format, error_mark) in [
        ("text", ": error["),
        ("compact", ": error: "),
        ("agent", "\"severity\":\"error\""),
    ] {
        let whole = check(&dir, &["--format", format, "--limit", "0"]);
        assert_eq!(summary(&whole), None, "{format}");
        let whole = String::from_utf8_lossy(&whole.stdout);
        assert_eq!(whole.lines().count(), 400, "{format}");
        let errors: Vec<&str> = whole.lines().filter(|l| l.contains(error_mark)).collect();
        assert_eq!(errors.len(), 320, "{format}: {whole}");

        let output = check(&dir, &["--format", format, "--quiet"]);
        assert_eq!(output.status.code(), Some(1), "{format}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(stdout.lines().collect::<Vec<_>>(), errors[..50], "{format}");
        assert_eq!(
            summary(&output).as_deref(),
            Some(SUMMARY_OF_350),
            "{format}"
        );
    }
}

/// REQ-0727: the code-scanning formats are whole unless `--limit` asks for
/// less.
#[test]
fn code_scanning_formats_are_cut_only_by_an_explicit_limit() {
    let dir = project();
    let output = check(&dir, &["--format", "sarif"]);
    assert_eq!(sarif_results(&output), 400);
    assert_eq!(summary(&output), None);

    let output = check(&dir, &["--format", "sarif", "--limit", "7"]);
    assert_eq!(sarif_results(&output), 7);
    assert!(summary(&output).is_some_and(|line| line.contains("393 more diagnostics")));

    let listed = |output: &Output, format: &str| {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if format == "github" {
            return stdout.lines().count();
        }
        let report: Value = serde_json::from_str(&stdout).expect("a GitLab report");
        report.as_array().expect("an array").len()
    };
    for format in ["github", "gitlab"] {
        let output = check(&dir, &["--format", format]);
        assert_eq!(listed(&output, format), 400, "{format}");
        assert_eq!(summary(&output), None, "{format}");

        let output = check(&dir, &["--format", format, "--limit", "7"]);
        assert_eq!(listed(&output, format), 7, "{format}");
        assert!(summary(&output).is_some_and(|line| line.contains("393 more diagnostics")));
    }
}

/// A project of one Kotlin file whose two warnings, each with a quickfix code action,
/// print before its `errors` errors.
fn small_project(errors: usize) -> tempfile::TempDir {
    let dir = silent_workspace();
    let mut text = String::from(
        "class Consumer<in T>\nclass S\nfun w0(): Consumer<in S>? = null\nfun w1(): Consumer<in S>? = null\n",
    );
    for property in 0..errors {
        text.push_str(&format!("val e{property}: Boolean = 1\n"));
    }
    std::fs::write(dir.path().join("A.kt"), text).expect("write source");
    dir
}

/// REQ-0670, REQ-0728: `--min-severity` filters before the limit cuts, and
/// no limit changes the exit code, whether it cuts errors or only warnings.
#[test]
fn no_limit_changes_the_exit_code() {
    for (errors, floor, fail_on, code) in [
        (2, None, "error", 1),
        (2, None, "warning", 1),
        (2, Some("warning"), "error", 1),
        (2, Some("error"), "hint", 1),
        (0, None, "error", 0),
        (0, None, "warning", 1),
        (0, Some("warning"), "information", 1),
        (0, Some("error"), "hint", 0),
    ] {
        let dir = small_project(errors);
        for limit in ["0", "1", "3"] {
            let mut args = vec!["--fail-on", fail_on, "--limit", limit];
            if let Some(floor) = floor {
                args.extend(["--min-severity", floor]);
            }
            let output = check(&dir, &args);
            assert_eq!(
                output.status.code(),
                Some(code),
                "{errors} {args:?}: {output:?}"
            );
        }
    }

    // The floor drops the warnings before the limit counts what it cuts.
    let output = check(
        &small_project(2),
        &["--min-severity", "error", "--limit", "1"],
    );
    assert_eq!(
        summary(&output).as_deref(),
        Some("vlie: 1 more diagnostic in 1 file not shown; pass --limit 0 or narrow the paths")
    );
}

/// The counts line of `--count-severities`, if `output`'s stderr has one.
fn counts(output: &Output) -> Option<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find(|line| line.starts_with("Found "))
        .map(str::to_owned)
}

/// REQ-7033: `--count-severities` counts what `--min-severity` and `--limit`
/// leave out, and lists and exits as a run without it does.
#[test]
fn the_counts_by_severity_precede_the_floor_and_the_limit() {
    for (errors, code) in [(2, 1), (0, 0)] {
        let dir = small_project(errors);
        let floor = ["--format", "json", "--min-severity", "error"];
        let plain = check(&dir, &floor);
        assert_eq!(counts(&plain), None);
        for more in [&[][..], &["--limit", "1"], &["--quiet"]] {
            let args = [&floor[..], &["--count-severities"], more].concat();
            let counted = check(&dir, &args);
            assert_eq!(counted.status.code(), Some(code), "{counted:?}");
            let expected = format!(
                "Found {errors} error(s), 2 warning(s), 0 information and 0 hint(s) before \
                 --min-severity and --limit."
            );
            assert_eq!(counts(&counted), Some(expected), "{args:?}");
            let listed = json_lines(&counted);
            let all = json_lines(&plain);
            let kept = if more.contains(&"--limit") { 1 } else { errors };
            assert_eq!(listed, all[..kept.min(all.len())], "{args:?}");
        }
    }
}

/// REQ-7033: `-Werror`'s error stands for warnings that the floor leaves out,
/// so it is counted and not listed, as in a run that never saw the warnings.
#[test]
fn a_werror_that_only_the_count_saw_is_not_listed() {
    let dir = silent_workspace();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("create folder");
        std::fs::write(path, text).expect("write source");
    };
    write(
        "src/A.java",
        "import java.util.List;\nclass A { List l; }\n",
    );
    write(
        ".vlie/project.json",
        r#"{"version": 2, "modules": [{"id": ":app", "path": ".", "dependencies": [],
            "compiler": {"java_compiler_args": ["-Werror", "-Xlint:rawtypes"]},
            "source_roots": [{"path": "src", "kind": "source", "language": "java"}]}]}"#,
    );
    let codes = |args: &[&str]| -> Vec<Value> {
        let all = json_lines(&check(&dir, args));
        all.into_iter()
            .filter(|d| d["severity"] == "error")
            .map(|d| d["code"].clone())
            .collect()
    };
    let json = ["--format", "json"];
    assert_eq!(codes(&json), ["J33002"]);
    let floor = [&json[..], &["--min-severity", "error"]].concat();
    assert!(codes(&floor).is_empty());
    let counted = [&floor[..], &["--count-severities"]].concat();
    assert!(codes(&counted).is_empty());
    let output = check(&dir, &counted);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let line = counts(&output).expect("the counts");
    assert!(line.starts_with("Found 1 error(s), 1 warning(s)"), "{line}");
}

/// REQ-0727, REQ-9801: a diagnostic a cut keeps carries all its fixes.
#[test]
fn a_cut_keeps_the_fixes_of_what_it_keeps() {
    // Two unresolved names, each with an import fix.
    let dir = import_fix_project("");
    std::fs::write(
        dir.path().join("A.java"),
        "class A { Single s; Single t; }\n",
    )
    .expect("write source");
    let all = json_lines(&check(&dir, &["--format", "json", "--limit", "0"]));
    let fixable: Vec<&Value> = all
        .iter()
        .filter(|d| d["codeActions"].as_array().is_some_and(|f| !f.is_empty()))
        .collect();
    assert!(fixable.len() >= 2, "{all:?}");
    assert_eq!(&all[0], fixable[0], "the first kept one has fixes: {all:?}");

    let cut = check(&dir, &["--format", "json", "--limit", "1"]);
    assert!(summary(&cut).is_some(), "{cut:?}");
    assert_eq!(json_lines(&cut), all[..1]);
}

/// REQ-0727, REQ-0730: `--output` holds the cut report, and stderr still
/// counts the rest.
#[test]
fn an_output_file_holds_the_cut_report() {
    let dir = small_project(2);
    let report = dir.path().join("report.txt");
    let output = check(
        &dir,
        &["--limit", "1", "--output", report.to_str().expect("UTF-8")],
    );
    assert!(output.stdout.is_empty(), "{output:?}");
    let text = std::fs::read_to_string(report).expect("the report");
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(summary(&output).is_some_and(|line| line.contains("3 more")));
}

#[test]
fn a_limit_that_is_not_a_count_is_a_usage_error() {
    let dir = small_project(0);
    for limit in ["--limit=-1", "--limit=all"] {
        let output = check(&dir, &[limit]);
        assert_eq!(output.status.code(), Some(2), "{limit}: {output:?}");
        assert!(output.stdout.is_empty(), "{limit}");
    }
}

/// Sixty Java errors in one file, and `extra` as one more member.
fn sixty_errors(extra: &str) -> String {
    let fields: String = (0..60)
        .map(|field| format!("    boolean e{field} = 1;\n"))
        .collect();
    format!("class A {{\n{fields}{extra}}}\n")
}

/// The next stderr line that counts what a watch's report left out.
fn watch_summary(watch: &Watch) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let line = watch
            .stderr_line(deadline.saturating_duration_since(Instant::now()))
            .expect("a summary line");
        if line.contains("not shown") {
            return line;
        }
    }
}

/// REQ-0727, REQ-0730: a watch cuts the initial report and each batch's, and
/// says so on stderr for each, `--quiet` or not.
#[test]
fn a_watch_cuts_and_counts_every_report() {
    const TEN_MORE: &str =
        "vlie: 10 more diagnostics in 1 file not shown; pass --limit 0 or narrow the paths";
    for quiet in [&[][..], &["--quiet"]] {
        let dir = silent_workspace();
        let a = dir.path().join("A.java");
        std::fs::write(&a, sixty_errors("")).expect("write");
        let watch = Watch::spawn(dir.path(), &[&["--format", "json"], quiet].concat());

        assert_eq!(watch_summary(&watch), TEN_MORE, "{quiet:?}");
        assert_eq!(watch.drain().len(), 50, "{quiet:?}");

        std::fs::write(&a, sixty_errors("    int more;\n")).expect("write");
        assert_eq!(watch_summary(&watch), TEN_MORE, "{quiet:?}");
        assert!(watch.next().is_some(), "the batch reports errors");
        assert_eq!(watch.drain().len(), 49, "{quiet:?}");
    }
}

/// REQ-0727: a SARIF watch writes whole reports, unless `--limit` cuts them.
#[test]
fn a_sarif_watch_is_cut_only_by_an_explicit_limit() {
    for (limit, listed) in [(None, 60), (Some("7"), 7)] {
        let dir = silent_workspace();
        let a = dir.path().join("A.java");
        std::fs::write(&a, sixty_errors("")).expect("write");
        let out = tempfile::tempdir().expect("tempdir");
        let report = out.path().join("report.sarif");
        let path = report.to_str().expect("UTF-8");
        let mut args = vec!["--format", "sarif", "--output", path];
        if let Some(limit) = limit {
            args.extend(["--limit", limit]);
        }
        let watch = Watch::spawn(dir.path(), &args);
        let results = |uri_of_b: bool| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                if let Ok(text) = std::fs::read_to_string(&report)
                    && let Ok(log) = serde_json::from_str::<Value>(&text)
                    && (!uri_of_b || text.contains("B.java"))
                {
                    return log["runs"][0]["results"].as_array().expect("results").len();
                }
                assert!(Instant::now() < deadline, "no report");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        assert_eq!(results(false), listed, "{limit:?}");

        // A second file with one error joins the next report, which stays whole.
        if limit.is_none() {
            std::fs::write(dir.path().join("B.java"), "class B { boolean b = 1; }\n")
                .expect("write");
            assert_eq!(results(true), 61);
        }
        drop(watch);
    }
}

/// REQ-0727, REQ-0730 and REQ-9501: explicit limits cut each document
/// batch before publication, leaving one complete JSON line on stdout and
/// the omission count on stderr.
#[test]
fn document_watch_limits_preserve_batch_framing() {
    const OMITTED: &str =
        "vlie: 53 more diagnostics in 1 file not shown; pass --limit 0 or narrow the paths";
    for format in ["sarif", "gitlab"] {
        let dir = silent_workspace();
        let source = dir.path().join("A.java");
        std::fs::write(&source, sixty_errors("")).expect("write");
        let watch = Watch::spawn(dir.path(), &["--format", format, "--limit", "7", "--quiet"]);
        let count = |report: Value| {
            let results = if format == "sarif" {
                &report["runs"][0]["results"]
            } else {
                &report
            };
            results.as_array().expect("results array").len()
        };

        assert_eq!(watch_summary(&watch), OMITTED, "{format}");
        assert_eq!(count(watch.next().expect("initial report")), 7, "{format}");
        assert!(watch.drain().is_empty(), "one document per batch: {format}");

        std::fs::write(&source, sixty_errors("    int more;\n")).expect("write");
        assert_eq!(watch_summary(&watch), OMITTED, "{format}");
        assert_eq!(count(watch.next().expect("edit report")), 7, "{format}");
        assert!(watch.drain().is_empty(), "one document per batch: {format}");
    }
}
