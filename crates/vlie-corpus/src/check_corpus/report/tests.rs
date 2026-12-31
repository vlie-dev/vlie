// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use crate::check_corpus::artifact::tests::run;

fn project(name: &str) -> &'static Project {
    projects::all().find(|p| p.name == name).unwrap()
}

fn statuses<'a>(rows: &[Row<'a>]) -> Vec<(&'a str, Status)> {
    rows.iter().map(|r| (r.project.name, r.status)).collect()
}

/// A project with no artifact reads as having no result, and comes first.
#[test]
fn a_project_without_an_artifact_has_no_result_and_ranks_first() {
    let measured = run("aaa", &[("hikaricp", 0)]).projects;
    let expected = [project("hikaricp"), project("disruptor")];
    let rows = rows(&expected, &measured);
    assert_eq!(
        statuses(&rows),
        [("disruptor", Status::NoResult), ("hikaricp", Status::Clean)]
    );
    assert_eq!(exit_status(&rows), 2);
}

/// Who reads `report.json` alone also learns which project is missing.
#[test]
fn the_report_file_names_the_projects_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let artifacts = dir.path().join("artifacts");
    std::fs::create_dir(&artifacts).unwrap();
    let measured = serde_json::to_string(&run("aaa", &[("hikaricp", 0)])).unwrap();
    std::fs::write(artifacts.join("run.json"), measured).unwrap();
    let args = ReportArgs {
        artifacts,
        out: dir.path().join("out"),
        projects: vec!["hikaricp".to_string(), "disruptor".to_string()],
        run_url: None,
        summary_limit: 1_000_000,
    };
    // A missing result is as bad as a crash.
    assert_eq!(super::run(&args).unwrap(), ExitCode::from(2));
    let written = std::fs::read(args.out.join("report.json")).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
    assert_eq!(written["without_result"], serde_json::json!(["disruptor"]));
    assert_eq!(written["projects"][0]["name"], "hikaricp");
    assert_eq!(written["projects"].as_array().unwrap().len(), 1);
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
    let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
    measured[0].fixed = 2;
    measured[1].crashed = true;
    measured[1].signal = Some(9);
    measured[2].added = 1;
    measured[2].regressed = true;
    measured[3].sync = SyncStatus::Unsynced;
    measured[5].failed_builds = vec!["sub: error".to_string()];
    measured[6].has_baseline = false;
    measured[6].counted = 3;
    measured[6].added = 3;
    measured[6].regressed = true;
    let expected: Vec<&Project> = names.into_iter().map(project).collect();
    let rows = rows(&expected, &measured);
    assert_eq!(
        statuses(&rows),
        [
            ("disruptor", Status::Crashed),
            ("jimfs", Status::Regressed),
            ("ck", Status::NoBaseline),
            ("slf4j", Status::Unsynced),
            ("cglib", Status::PartialSync),
            ("hikaricp", Status::Fixed),
            ("junit4", Status::Clean),
        ]
    );
    assert_eq!(exit_status(&rows), 2);
    assert_eq!(exit_status(&rows[1..]), 1);
    assert_eq!(exit_status(&rows[2..]), 1);
    assert_eq!(exit_status(&rows[3..]), 0);
}

/// A project with unresolved dependencies is partly synced, and its row
/// and section say which builds failed and which only left them.
#[test]
fn unresolved_and_failed_builds_are_reported_apart() {
    let names = ["hikaricp", "cglib"];
    let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
    measured[0].unresolved_builds = vec![".: module :a: 1\nmodule :b: 1".to_string()];
    measured[1].failed_builds = vec!["sub: error".to_string()];
    measured[1].unresolved_builds = vec![".: module :c: 1".to_string()];
    let expected: Vec<&Project> = names.into_iter().map(project).collect();
    let rows = rows(&expected, &measured);
    assert!(rows.iter().all(|r| r.status == Status::PartialSync));

    let mut md = String::new();
    table(&mut md, &rows.iter().collect::<Vec<_>>());
    assert!(
        md.contains("| 1 build(s) with unresolved dependencies |"),
        "{md}"
    );
    assert!(
        md.contains("| 1 build(s) failed, 1 with unresolved dependencies |"),
        "{md}"
    );

    let mut md = String::new();
    for row in &rows {
        details(&mut md, row);
    }
    assert_eq!(md.matches("failed to sync").count(), 1, "{md}");
    assert_eq!(
        md.matches("left dependencies unresolved").count(),
        2,
        "{md}"
    );
    assert!(md.contains("- `module :b: 1`"), "{md}");
}

/// The latest run of a project wins, and the merged run keeps the
/// harness's concurrency and names the commit most projects share.
#[test]
fn the_latest_run_of_a_project_wins() {
    let mut older = run("aaa", &[("hikaricp", 5), ("jimfs", 1)]);
    older.started_unix = 1;
    older.harness_jobs = 4;
    let mut newer = run("bbb", &[("hikaricp", 7)]);
    newer.started_unix = 2;
    older.projects[0].by_code.insert("J06004".into(), 5);
    older.projects[1].by_code.insert("J06005".into(), 1);
    newer.projects[0].by_code.insert("K06004".into(), 7);
    let merged = merge(&[newer, older]);
    assert_eq!(
        merged.observed_codes,
        ["J06005".to_owned(), "K06004".to_owned()]
            .into_iter()
            .collect()
    );
    let counted: Vec<(&str, usize)> = merged
        .projects
        .iter()
        .map(|p| (p.name.as_str(), p.counted))
        .collect();
    assert_eq!(counted, [("hikaricp", 7), ("jimfs", 1)]);
    assert_eq!(merged.harness_jobs, 4);
    assert_eq!(commits(&merged.projects), [("aaa", 1), ("bbb", 1)]);
}

/// `latest.json` and a file that isn't a run are skipped.
#[test]
fn only_run_artifacts_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let one = run("aaa", &[("hikaricp", 1)]);
    std::fs::write(
        dir.path().join("aaa.json"),
        serde_json::to_string(&one).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("latest.json"),
        serde_json::to_string(&run("zzz", &[("jimfs", 9)])).unwrap(),
    )
    .unwrap();
    std::fs::write(dir.path().join("other.json"), "{}").unwrap();
    let runs = read_runs(dir.path()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].commit, "aaa");
}

/// An added error is listed with a link to its line at the pinned commit,
/// and an out-of-memory kill is named as one.
#[test]
fn the_page_links_added_errors_and_names_an_out_of_memory_kill() {
    let mut measured = run("aaa", &[("hikaricp", 1), ("disruptor", 0)]).projects;
    measured[0].added = 1;
    measured[0].regressed = true;
    measured[0].added_entries = vec![BaselineEntry {
        file: "src/main/java/My File.java".to_string(),
        line: 12,
        code: "J06001".to_string(),
    }];
    measured[1].crashed = true;
    measured[1].signal = Some(9);
    let expected = [project("hikaricp"), project("disruptor")];
    let page = render(&[("aaa", 2)], &rows(&expected, &measured), None, usize::MAX);
    let hikari = project("hikaricp");
    assert!(page.contains(&format!(
        "[`src/main/java/My File.java:12`](https://github.com/{}/blob/{}/src/main/java/My%20File.java#L12)",
        hikari.repo, hikari.commit
    )));
    // The helper's artifacts record 1 s and no peak memory, so the
    // memory clause is left out.
    assert!(page.contains("most likely out of memory, after 1 s."));
    assert!(page.contains("1 added error(s), by code: `J06001` 1."));
}

/// REQ-7925: the page shows a sync error, and says whether the check ran
/// without a classpath or against an earlier model.
#[test]
fn the_page_shows_a_sync_error_and_which_model_the_check_used() {
    for (sync, sentence) in [
        (SyncStatus::Unsynced, "ran without a classpath"),
        (SyncStatus::Synced, "used the model an earlier sync wrote"),
    ] {
        let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
        measured[0].sync = sync;
        measured[0].sync_error = Some("broken rule (module `:nested`)".to_string());
        let expected = [project("hikaricp")];
        let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
        assert!(page.contains(sentence), "{page}");
        assert!(page.contains("broken rule (module `:nested`)"), "{page}");
    }
}

/// REQ-3761: a stale baseline is named on the project's page, and an
/// added error still reads as a regression.
#[test]
fn the_page_names_a_stale_baseline() {
    let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
    measured[0].baseline_stale = Some("it was recorded on another machine".to_string());
    let expected = [project("hikaricp")];
    let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
    assert!(
        page.contains("baseline is stale: `it was recorded on another machine`"),
        "{page}"
    );

    // Counted in the summary and marked in the table, not read as clean.
    let stale = rows(&expected, &measured);
    assert_eq!(statuses(&stale), [("hikaricp", Status::StaleBaseline)]);
    assert!(summary_line(&stale).contains("1 with a stale baseline"));
    assert!(summary_line(&stale).contains("0 clean"));
    assert!(page.contains("| hikaricp | stale baseline |"), "{page}");
    assert_eq!(exit_status(&stale), 0, "staleness alone does not fail");

    measured[0].added = 1;
    let regressed = rows(&expected, &measured);
    assert_eq!(statuses(&regressed), [("hikaricp", Status::Regressed)]);
}

/// REQ-3761: a stale regressed project's report names the recorded and
/// current machine and toolchain before listing added errors.
#[test]
fn a_stale_regressed_project_names_its_required_environment_before_added_errors() {
    use crate::check_corpus::environment::{Environment, tests::env};

    let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
    let current = env(
        "github-actions-ubuntu-24.04",
        "linux-x86_64-117216f71a0df925",
    );
    let mut measured = run("aaa", &[("hikaricp", 1)]).projects;
    measured[0].baseline_stale = Environment::compare(Some(&recorded), Some(&current))
        .staleness()
        .map(str::to_owned);
    measured[0].added = 1;
    measured[0].regressed = true;
    measured[0].added_entries = vec![BaselineEntry {
        file: "src/main/java/A.java".to_string(),
        line: 7,
        code: "J06004".to_string(),
    }];

    let expected = [project("hikaricp")];
    let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
    let stale_pos = page
        .find("The project's baseline is stale:")
        .expect("stale notice in details");
    let added_pos = page
        .find("1 added error(s)")
        .expect("added errors in details");
    assert!(stale_pos < added_pos, "{page}");
    let before_errors = &page[stale_pos..added_pos];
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

/// REQ-3761: stale environment identifiers containing Markdown markup,
/// HTML-like punctuation, backticks or newlines render literally before
/// the added-error list.
#[test]
fn a_stale_project_renders_markup_and_backticks_in_environment_literally_before_added_errors() {
    use crate::check_corpus::environment::{Environment, tests::env};

    let recorded = env("arm64_worker_<tag>`*dev*", "linux-aarch64-`7ea5`");
    let current = env("runner_[x64](url)", "linux-x86_64-117216f71a0df925");
    let why = Environment::compare(Some(&recorded), Some(&current))
        .staleness()
        .expect("stale across environments")
        .to_owned();

    let mut measured = run("aaa", &[("hikaricp", 1)]).projects;
    measured[0].baseline_stale = Some(why.clone());
    measured[0].added = 1;
    measured[0].regressed = true;
    measured[0].added_entries = vec![BaselineEntry {
        file: "src/main/java/A.java".to_string(),
        line: 7,
        code: "J06004".to_string(),
    }];

    let expected = [project("hikaricp")];
    let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
    let stale_pos = page
        .find("The project's baseline is stale:")
        .expect("stale notice in details");
    let added_pos = page
        .find("1 added error(s)")
        .expect("added errors in details");
    assert!(stale_pos < added_pos, "{page}");
    let before_errors = &page[stale_pos..added_pos];
    let expected_span = format!("The project's baseline is stale: {}.", code(&why));
    assert!(before_errors.contains(&expected_span), "{before_errors}");
    assert!(before_errors.contains("``"), "{before_errors}");

    // A multiline provenance string renders inside a fenced block before added errors.
    let multiline = "recorded on v1 machine `a`\nline two <tag>";
    measured[0].baseline_stale = Some(multiline.to_owned());
    let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
    let stale_pos = page
        .find("The project's baseline is stale:")
        .expect("multiline stale notice in details");
    let added_pos = page
        .find("1 added error(s)")
        .expect("added errors in details");
    assert!(stale_pos < added_pos, "{page}");
    let before_errors = &page[stale_pos..added_pos];
    assert!(before_errors.contains(&fence(multiline)), "{before_errors}");
}

/// Text holding backticks can't close the fence or the span around it.
#[test]
fn fences_and_spans_outlast_the_backticks_inside() {
    assert_eq!(
        fence("panic at ```x```"),
        "````text\npanic at ```x```\n````"
    );
    assert_eq!(fence("plain"), "```text\nplain\n```");
    assert_eq!(
        code("<artifactId>a_b</artifactId>"),
        "`<artifactId>a_b</artifactId>`"
    );
    assert_eq!(code("a `b` c"), "``a `b` c``");
    assert_eq!(code("`edge"), "`` `edge ``");
}

/// REQ-7033: the summary gives each project's diagnostics of every severity,
/// and the warnings don't change its status.
#[test]
fn the_summary_counts_every_severity() {
    let mut measured = run("aaa", &[("hikaricp", 0), ("jimfs", 0)]).projects;
    measured[0].severities = Some(crate::check_corpus::artifact::SeverityCounts {
        error: 0,
        warning: 41,
        information: 3,
        hint: 2,
    });
    let rows = rows(&[project("hikaricp"), project("jimfs")], &measured);
    let page = render(&[("aaa", 2)], &rows, None, usize::MAX);
    assert!(
        page.contains("| hikaricp | clean | 0 (0) | 0 | 0 | 41 | 3 | 2 | synced |"),
        "{page}"
    );
    // An artifact written before the counts existed.
    assert!(
        page.contains("| jimfs | clean | 0 (0) | 0 | 0 | | | | synced |"),
        "{page}"
    );
    assert!(page.contains("Warnings, which are only counted: 41."));
    assert_eq!(exit_status(&rows), 0);
}

/// Past the limit the page drops project details and says where they are.
#[test]
fn the_summary_stays_under_its_limit() {
    let names = ["hikaricp", "disruptor", "jimfs"];
    let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
    for project in &mut measured {
        project.crashed = true;
        project.panic = Some("x".repeat(2000));
    }
    let expected: Vec<&Project> = names.into_iter().map(project).collect();
    let rows = rows(&expected, &measured);
    let full = render(&[("aaa", 3)], &rows, None, usize::MAX);
    let cut = render(&[("aaa", 3)], &rows, None, 4000);
    assert!(cut.len() <= 4000, "{} bytes", cut.len());
    assert!(cut.contains("more project(s) are left out"));
    assert!(!full.contains("left out"));
}

/// Runs measured at several commits name each commit in the header.
#[test]
fn a_report_over_several_commits_names_them() {
    let measured = run("aaa", &[("hikaricp", 0)]).projects;
    let rows = rows(&[project("hikaricp")], &measured);
    let page = render(&[("aaa", 2), ("bbb", 1)], &rows, None, usize::MAX);
    assert!(page.contains("measured at 2 commits: `aaa` (2 project(s)), `bbb` (1 project(s))"));
}

/// An unknown project name fails before anything is read.
#[test]
fn an_unknown_project_name_is_refused() {
    assert!(expected_projects(&["no-such-project".to_string()]).is_err());
    assert_eq!(
        expected_projects(&[]).unwrap().len(),
        projects::all().count()
    );
}

/// A determinism check compares two runs with each other and nothing with the
/// baseline, so it is no result, and never hides a measurement.
#[test]
fn a_determinism_check_is_no_result() {
    let mut check = run("bbb", &[("hikaricp", 0), ("jimfs", 0)]);
    check.started_unix = 2;
    for project in &mut check.projects {
        project.determinism = true;
    }
    let measured = run("aaa", &[("jimfs", 4)]);
    let merged = merge(&[measured, check]);
    let rows = rows(&[project("hikaricp"), project("jimfs")], &merged.projects);
    assert_eq!(
        statuses(&rows),
        [("hikaricp", Status::NoResult), ("jimfs", Status::Clean)]
    );
    assert_eq!(merged.projects[0].counted, 4);
}

/// REQ-7030: a model with an incomplete compilation is partly synced in the
/// report too, with no failed build to name.
#[test]
fn an_incomplete_model_is_partly_synced() {
    let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
    measured[0].model_incomplete = true;
    let rows = rows(&[project("hikaricp")], &measured);
    assert_eq!(statuses(&rows), [("hikaricp", Status::PartialSync)]);
    let page = render(&[("aaa", 1)], &rows, None, usize::MAX);
    assert!(!page.contains("| synced |"), "{page}");
}

/// A file that isn't UTF-8 is skipped like any other that isn't a run, and a
/// run that left no artifact directory has every project without a result.
#[test]
fn an_unreadable_artifact_or_directory_leaves_its_projects_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("aaa.json"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(dir.path().join("bbb.json"), "").unwrap();
    assert!(read_runs(dir.path()).unwrap().is_empty());
    assert!(read_runs(&dir.path().join("absent")).unwrap().is_empty());
}

/// A crash counted nothing, so its row holds no zero that would read as a
/// project without errors.
#[test]
fn a_crashed_project_has_no_counts() {
    let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
    measured[0].crashed = true;
    let rows = rows(&[project("hikaricp")], &measured);
    let mut md = String::new();
    table(&mut md, &rows.iter().collect::<Vec<_>>());
    assert!(
        md.contains("| hikaricp | crashed | | | | | | | synced |"),
        "{md}"
    );
}
