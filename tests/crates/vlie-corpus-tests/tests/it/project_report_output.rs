// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The public report reads persisted artifacts and produces the JSON and Markdown
//! that CI and readers consume.

use std::path::Path;
use std::process::{Command, ExitCode};

use serde_json::{Value, json};
use vlie_real_project_corpus::check_corpus::{ReportArgs, run_report};
use vlie_real_project_corpus::projects::{self, Project};

use super::support::vlie_corpus_bin;

fn project(name: &str) -> &'static Project {
    projects::all().find(|p| p.name == name).unwrap()
}

/// The public run-artifact schema, with the same default fixture measurements
/// as the report tests previously serialized from the internal artifact type.
fn artifact(commit: &str, name: &str, counted: usize) -> Value {
    json!({
        "name": name, "commit": commit, "sync": "synced", "model_incomplete": false,
        "determinism": false, "exclusions": [], "download_secs": 0.0, "sync_secs": 0.0,
        "duration_secs": 1.0, "peak_rss_bytes": 0, "cache_hit": false, "lines": 0,
        "counted": counted, "severities": null, "by_code": {}, "distinct_file_code": 0,
        "distinct_codes": 0, "top_files": [], "parse_failure_files": 0,
        "unresolved_per_kloc": 0.0, "added": 0, "regressed": false, "crashed": false,
        "panic": null, "has_baseline": true, "baseline": 0, "added_entries": [],
        "fixed": 0, "fixed_entries": [],
        "environment": {"version": 1, "machine": "test", "toolchain": "jdk"},
        "baseline_stale": null, "exit_code": 0, "signal": null, "sync_error": null,
        "failed_builds": [], "unresolved_builds": []
    })
}

fn run(commit: &str, projects: &[(&str, usize)]) -> Value {
    json!({
        "commit": commit, "started_unix": 0, "harness_jobs": 1,
        "duration_secs": 0.0, "observed_codes": [],
        "projects": projects.iter().map(|(name, count)| artifact(commit, name, *count)).collect::<Vec<_>>()
    })
}

fn write_run(dir: &Path, name: &str, run: &Value) {
    std::fs::write(dir.join(name), serde_json::to_string(run).unwrap()).unwrap();
}

struct ReportOutput {
    status: ExitCode,
    json: Value,
    page: String,
    summary: String,
}

fn report(names: &[&str], runs: &[Value], limit: usize) -> ReportOutput {
    let dir = tempfile::tempdir().unwrap();
    let artifacts = dir.path().join("artifacts");
    let out = dir.path().join("out");
    std::fs::create_dir(&artifacts).unwrap();
    for (index, run) in runs.iter().enumerate() {
        write_run(&artifacts, &format!("run-{index}.json"), run);
    }
    let args = ReportArgs {
        artifacts,
        out: out.clone(),
        projects: names.iter().map(|name| (*name).to_string()).collect(),
        run_url: None,
        summary_limit: limit,
    };
    let status = run_report(&args).unwrap();
    let json = serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
    let page = std::fs::read_to_string(out.join("report.md")).unwrap();
    let summary = std::fs::read_to_string(out.join("summary.md")).unwrap();
    ReportOutput {
        status,
        json,
        page,
        summary,
    }
}

/// Read the project and status columns of the report tables, preserving their
/// emitted order across both the attention and the collapsed sections.
fn statuses(page: &str) -> Vec<(&str, &str)> {
    page.lines()
        .filter_map(|line| {
            let mut cells = line.strip_prefix("| ")?.split('|').map(str::trim);
            let name = cells.next()?;
            let status = cells.next()?;
            (!matches!(name, "Project" | "---")).then_some((name, status))
        })
        .collect()
}

/// A project with no artifact reads as having no result, and comes first.
#[test]
fn a_project_without_an_artifact_has_no_result_and_ranks_first() {
    let measured = run("aaa", &[("hikaricp", 0)]);
    let result = report(&["hikaricp", "disruptor"], &[measured], usize::MAX);
    assert_eq!(
        statuses(&result.page),
        [("disruptor", "no result"), ("hikaricp", "clean")]
    );
    assert_eq!(result.status, ExitCode::from(2));
}

/// Each status ranks in its place, and the exit code follows the worst.
#[test]
fn statuses_rank_the_worst_first() {
    let names = [
        "hikaricp",
        "disruptor",
        "jimfs",
        "slf4j",
        "junit4",
        "cglib",
        "ck",
    ];
    let mut measured = run("aaa", &names.map(|n| (n, 0)));
    let entries = measured["projects"].as_array_mut().unwrap();
    entries[0]["fixed"] = json!(2);
    entries[1]["crashed"] = json!(true);
    entries[1]["signal"] = json!(9);
    entries[2]["added"] = json!(1);
    entries[2]["regressed"] = json!(true);
    entries[3]["sync"] = json!("unsynced");
    entries[5]["failed_builds"] = json!(["sub: error"]);
    entries[6]["has_baseline"] = json!(false);
    entries[6]["counted"] = json!(3);
    entries[6]["added"] = json!(3);
    entries[6]["regressed"] = json!(true);
    let result = report(&names, std::slice::from_ref(&measured), usize::MAX);
    let order = statuses(&result.page);
    assert_eq!(
        order,
        [
            ("disruptor", "crashed"),
            ("jimfs", "regressed"),
            ("ck", "no baseline"),
            ("slf4j", "not synced"),
            ("cglib", "partly synced"),
            ("hikaricp", "fixed errors"),
            ("junit4", "clean"),
        ]
    );
    assert_eq!(result.status, ExitCode::from(2));
    for (start, code) in [(1, 1), (2, 1), (3, 0)] {
        let subset: Vec<_> = order[start..].iter().map(|(name, _)| *name).collect();
        let result = report(&subset, std::slice::from_ref(&measured), usize::MAX);
        assert_eq!(result.status, ExitCode::from(code));
    }
}

/// A project with unresolved dependencies is partly synced, and its row
/// and section say which builds failed and which only left them.
#[test]
fn unresolved_and_failed_builds_are_reported_apart() {
    let names = ["hikaricp", "cglib"];
    let mut measured = run("aaa", &names.map(|n| (n, 0)));
    measured["projects"][0]["unresolved_builds"] = json!([".: module :a: 1\nmodule :b: 1"]);
    measured["projects"][1]["failed_builds"] = json!(["sub: error"]);
    measured["projects"][1]["unresolved_builds"] = json!([".: module :c: 1"]);
    let md = report(&names, &[measured], usize::MAX).page;
    let rows = statuses(&md);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|(_, status)| *status == "partly synced"));
    assert!(
        md.contains("| 1 build(s) with unresolved dependencies |"),
        "{md}"
    );
    assert!(
        md.contains("| 1 build(s) failed, 1 with unresolved dependencies |"),
        "{md}"
    );
    assert_eq!(md.matches("failed to sync").count(), 1, "{md}");
    assert_eq!(
        md.matches("left dependencies unresolved").count(),
        2,
        "{md}"
    );
    assert!(md.contains("- `module :b: 1`"), "{md}");
}

/// The latest run of a project wins, and the merged run keeps the harness's
/// concurrency and names the commit most projects share.
#[test]
fn the_latest_run_of_a_project_wins() {
    let mut older = run("aaa", &[("hikaricp", 5), ("jimfs", 1)]);
    older["started_unix"] = json!(1);
    older["harness_jobs"] = json!(4);
    let mut newer = run("bbb", &[("hikaricp", 7)]);
    newer["started_unix"] = json!(2);
    older["projects"][0]["by_code"] = json!({"J06004": 5});
    older["projects"][1]["by_code"] = json!({"J06005": 1});
    newer["projects"][0]["by_code"] = json!({"K06004": 7});
    let result = report(&["hikaricp", "jimfs"], &[newer, older], usize::MAX);
    assert_eq!(result.json["observed_codes"], json!(["J06005", "K06004"]));
    let counted: Vec<_> = result.json["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap(), p["counted"].as_u64().unwrap()))
        .collect();
    assert_eq!(counted, [("hikaricp", 7), ("jimfs", 1)]);
    assert_eq!(result.json["harness_jobs"], 4);
    assert!(
        result
            .page
            .contains("measured at 2 commits: `aaa` (1 project(s)), `bbb` (1 project(s))")
    );
}

/// `latest.json` and a file that isn't a run are skipped.
#[test]
fn only_run_artifacts_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let artifacts = dir.path().join("artifacts");
    let out = dir.path().join("out");
    std::fs::create_dir(&artifacts).unwrap();
    write_run(&artifacts, "aaa.json", &run("aaa", &[("hikaricp", 1)]));
    write_run(&artifacts, "latest.json", &run("zzz", &[("jimfs", 9)]));
    std::fs::write(artifacts.join("other.json"), "{}").unwrap();
    let output = Command::new(vlie_corpus_bin())
        .arg("check-corpus-report")
        .arg("--artifacts")
        .arg(&artifacts)
        .arg("--out")
        .arg(&out)
        .args(["--projects", "hikaricp,jimfs"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("other.json: not a run artifact"),
        "{stderr}"
    );
    assert!(!stderr.contains("latest.json"), "{stderr}");
    let report: Value =
        serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["projects"].as_array().unwrap().len(), 1);
    assert_eq!(report["commit"], "aaa");
    assert_eq!(report["projects"][0]["name"], "hikaricp");
    assert_eq!(report["without_result"], json!(["jimfs"]));
}

/// An added error is listed with a link to its pinned source line, and an
/// out-of-memory kill is named as one.
#[test]
fn the_page_links_added_errors_and_names_an_out_of_memory_kill() {
    let mut measured = run("aaa", &[("hikaricp", 1), ("disruptor", 0)]);
    measured["projects"][0]["added"] = json!(1);
    measured["projects"][0]["regressed"] = json!(true);
    measured["projects"][0]["added_entries"] =
        json!([{"file": "src/main/java/My File.java", "line": 12, "code": "J06001"}]);
    measured["projects"][1]["crashed"] = json!(true);
    measured["projects"][1]["signal"] = json!(9);
    let page = report(&["hikaricp", "disruptor"], &[measured], usize::MAX).page;
    let hikari = project("hikaricp");
    assert!(page.contains(&format!(
        "[`src/main/java/My File.java:12`](https://github.com/{}/blob/{}/src/main/java/My%20File.java#L12)",
        hikari.repo, hikari.commit
    )));
    assert!(page.contains("most likely out of memory, after 1 s."));
    assert!(page.contains("1 added error(s), by code: `J06001` 1."));
}

/// REQ-7925: the page says whether sync ran without a classpath or against an
/// earlier model.
#[test]
fn the_page_shows_a_sync_error_and_which_model_the_check_used() {
    for (sync, sentence) in [
        ("unsynced", "ran without a classpath"),
        ("synced", "used the model an earlier sync wrote"),
    ] {
        let mut measured = run("aaa", &[("hikaricp", 0)]);
        measured["projects"][0]["sync"] = json!(sync);
        measured["projects"][0]["sync_error"] = json!("broken rule (module `:nested`)");
        let page = report(&["hikaricp"], &[measured], usize::MAX).page;
        assert!(page.contains(sentence), "{page}");
        assert!(page.contains("broken rule (module `:nested`)"), "{page}");
    }
}

/// REQ-3761: a stale baseline is named on the project's page, and an added
/// error still reads as a regression.
#[test]
fn the_page_names_a_stale_baseline() {
    let mut measured = run("aaa", &[("hikaricp", 0)]);
    measured["projects"][0]["baseline_stale"] = json!("it was recorded on another machine");
    let result = report(&["hikaricp"], std::slice::from_ref(&measured), usize::MAX);
    let page = result.page;
    assert!(
        page.contains("baseline is stale: `it was recorded on another machine`"),
        "{page}"
    );
    assert_eq!(statuses(&page), [("hikaricp", "stale baseline")]);
    assert!(page.contains("1 with a stale baseline"));
    assert!(page.contains("0 clean"));
    assert!(page.contains("| hikaricp | stale baseline |"), "{page}");
    assert_eq!(
        result.status,
        ExitCode::from(0),
        "staleness alone does not fail"
    );
    measured["projects"][0]["added"] = json!(1);
    let result = report(&["hikaricp"], &[measured], usize::MAX);
    assert_eq!(statuses(&result.page), [("hikaricp", "regressed")]);
}

fn stale_regression(reason: &str) -> Value {
    let mut measured = run("aaa", &[("hikaricp", 1)]);
    let artifact = &mut measured["projects"][0];
    artifact["baseline_stale"] = json!(reason);
    artifact["added"] = json!(1);
    artifact["regressed"] = json!(true);
    artifact["added_entries"] =
        json!([{"file": "src/main/java/A.java", "line": 7, "code": "J06004"}]);
    measured
}

fn before_added_errors(page: &str) -> &str {
    let stale_pos = page
        .find("The project's baseline is stale:")
        .expect("stale notice in details");
    let added_pos = page
        .find("1 added error(s)")
        .expect("added errors in details");
    assert!(stale_pos < added_pos, "{page}");
    &page[stale_pos..added_pos]
}

/// REQ-3761: the report names recorded/current machine and toolchain before
/// the added-error list. The reason is the public artifact's recorded text.
#[test]
fn a_stale_regressed_project_names_its_required_environment_before_added_errors() {
    let reason = "machine and toolchain differ: recorded on v1 machine arm64-worker (linux-aarch64-7ea5bc1988f5de60), current is v1 machine github-actions-ubuntu-24.04 (linux-x86_64-117216f71a0df925)";
    let page = report(&["hikaricp"], &[stale_regression(reason)], usize::MAX).page;
    let before_errors = before_added_errors(&page);
    assert!(before_errors.contains("arm64-worker"), "{before_errors}");
    assert!(
        before_errors.contains("linux-aarch64-7ea5bc1988f5de60"),
        "{before_errors}"
    );
    assert!(
        before_errors.contains("github-actions-ubuntu-24.04"),
        "{before_errors}"
    );
    assert!(
        before_errors.contains("linux-x86_64-117216f71a0df925"),
        "{before_errors}"
    );
}

/// REQ-3761: markup, tag punctuation, backticks and newlines render literally
/// in a stale baseline reason before the added-error list.
#[test]
fn a_stale_project_renders_markup_and_backticks_in_environment_literally_before_added_errors() {
    let why = "machine and toolchain differ: recorded on v1 machine arm64_worker_<tag>`*dev* (linux-aarch64-`7ea5`), current is v1 machine runner_[x64](url) (linux-x86_64-117216f71a0df925)";
    let page = report(&["hikaricp"], &[stale_regression(why)], usize::MAX).page;
    let before_errors = before_added_errors(&page);
    let expected_span = format!("The project's baseline is stale: ``{why}``.");
    assert!(before_errors.contains(&expected_span), "{before_errors}");
    assert!(before_errors.contains("``"), "{before_errors}");
    let multiline = "recorded on v1 machine `a`\nline two <tag>";
    let page = report(&["hikaricp"], &[stale_regression(multiline)], usize::MAX).page;
    let before_errors = before_added_errors(&page);
    assert!(
        before_errors.contains("```text\nrecorded on v1 machine `a`\nline two <tag>\n```"),
        "{before_errors}"
    );
}

/// Text holding backticks can't close the emitted fence or span around it.
#[test]
fn fences_and_spans_outlast_the_backticks_inside() {
    for (panic, expected) in [
        ("panic at ```x```", "````text\npanic at ```x```\n````"),
        ("plain", "```text\nplain\n```"),
    ] {
        let mut measured = run("aaa", &[("hikaricp", 0)]);
        measured["projects"][0]["crashed"] = json!(true);
        measured["projects"][0]["panic"] = json!(panic);
        let page = report(&["hikaricp"], &[measured], usize::MAX).page;
        let start = page.find("```").unwrap();
        let block = page[start..].split("\n\n").next().unwrap();
        assert_eq!(block, expected);
    }
    for (reason, expected) in [
        (
            "<artifactId>a_b</artifactId>",
            "`<artifactId>a_b</artifactId>`",
        ),
        ("a `b` c", "``a `b` c``"),
        ("`edge", "`` `edge ``"),
    ] {
        let mut measured = run("aaa", &[("hikaricp", 0)]);
        measured["projects"][0]["baseline_stale"] = json!(reason);
        let page = report(&["hikaricp"], &[measured], usize::MAX).page;
        let rendered = page
            .lines()
            .find_map(|line| line.strip_prefix("The project's baseline is stale: "))
            .unwrap();
        assert_eq!(rendered.split_once(". Fixed errors").unwrap().0, expected);
    }
}

/// REQ-7033: the summary gives every severity, and warnings don't change status.
#[test]
fn the_summary_counts_every_severity() {
    let mut measured = run("aaa", &[("hikaricp", 0), ("jimfs", 0)]);
    measured["projects"][0]["severities"] =
        json!({"error": 0, "warning": 41, "information": 3, "hint": 2});
    let result = report(&["hikaricp", "jimfs"], &[measured], usize::MAX);
    let page = result.page;
    assert!(
        page.contains("| hikaricp | clean | 0 (0) | 0 | 0 | 41 | 3 | 2 | synced |"),
        "{page}"
    );
    assert!(
        page.contains("| jimfs | clean | 0 (0) | 0 | 0 | | | | synced |"),
        "{page}"
    );
    assert!(page.contains("Warnings, which are only counted: 41."));
    assert_eq!(result.status, ExitCode::from(0));
}

/// Past the limit the summary drops project details and says where they are.
#[test]
fn the_summary_stays_under_its_limit() {
    let names = ["hikaricp", "disruptor", "jimfs"];
    let mut measured = run("aaa", &names.map(|n| (n, 0)));
    for project in measured["projects"].as_array_mut().unwrap() {
        project["crashed"] = json!(true);
        project["panic"] = json!("x".repeat(2000));
    }
    let result = report(&names, &[measured], 4000);
    assert!(
        result.summary.len() <= 4000,
        "{} bytes",
        result.summary.len()
    );
    assert!(result.summary.contains("more project(s) are left out"));
    assert!(!result.page.contains("left out"));
}

/// Runs measured at several commits name each commit in the header.
#[test]
fn a_report_over_several_commits_names_them() {
    let older = run("aaa", &[("hikaricp", 0), ("jimfs", 0)]);
    let newer = run("bbb", &[("disruptor", 0)]);
    let page = report(
        &["hikaricp", "jimfs", "disruptor"],
        &[older, newer],
        usize::MAX,
    )
    .page;
    assert!(page.contains("measured at 2 commits: `aaa` (2 project(s)), `bbb` (1 project(s))"));
}

/// A determinism check is no result and never hides a measurement.
#[test]
fn a_determinism_check_is_no_result() {
    let mut check = run("bbb", &[("hikaricp", 0), ("jimfs", 0)]);
    check["started_unix"] = json!(2);
    for project in check["projects"].as_array_mut().unwrap() {
        project["determinism"] = json!(true);
    }
    let measured = run("aaa", &[("jimfs", 4)]);
    let result = report(&["hikaricp", "jimfs"], &[measured, check], usize::MAX);
    assert_eq!(
        statuses(&result.page),
        [("hikaricp", "no result"), ("jimfs", "clean")]
    );
    assert_eq!(result.json["projects"][0]["counted"], 4);
}

/// REQ-7030: model incompleteness is partly synced even with no failed build.
#[test]
fn an_incomplete_model_is_partly_synced() {
    let mut measured = run("aaa", &[("hikaricp", 0)]);
    measured["projects"][0]["model_incomplete"] = json!(true);
    let page = report(&["hikaricp"], &[measured], usize::MAX).page;
    assert_eq!(statuses(&page), [("hikaricp", "partly synced")]);
    assert!(!page.contains("| synced |"), "{page}");
}

/// A crash counted nothing, so its status table holds no misleading zero.
#[test]
fn a_crashed_project_has_no_counts() {
    let mut measured = run("aaa", &[("hikaricp", 0)]);
    measured["projects"][0]["crashed"] = json!(true);
    let page = report(&["hikaricp"], &[measured], usize::MAX).page;
    assert!(
        page.contains("| hikaricp | crashed | | | | | | | synced |"),
        "{page}"
    );
}

/// A legacy artifact has no environment, which reads as unknown.
#[test]
fn a_legacy_artifact_loads_with_unknown_environment() {
    let mut old = run("aaa", &[("guava", 10)]);
    let project = old["projects"][0].as_object_mut().unwrap();
    project.remove("environment");
    project.remove("baseline_stale");
    let result = report(&["guava"], &[old], usize::MAX);
    let projects = result.json["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1);
    assert!(projects[0].get("environment").unwrap().is_null());
    assert!(projects[0].get("baseline_stale").unwrap().is_null());
}
