// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_test_mocks::xtask_reports::{MemoryReportSink, Publication};
use vlie_xtask_core::report::{Pipeline, RenderedReport, ReportInput, Run, render};

fn report(pipeline: Pipeline, needs: &str) -> RenderedReport {
    render(
        &MemoryFiles::default(),
        ReportInput {
            pipeline,
            run: Run {
                time: "2027-01-02T00:00:00Z".to_owned(),
                ..Run::default()
            },
            artifacts: Path::new("artifacts"),
            needs,
            previous: None,
        },
    )
    .unwrap()
}

#[test]
fn a_failed_report_publishes_all_files_before_returning_its_verdict() {
    let rendered = report(Pipeline::Ci, "{");
    let sink = MemoryReportSink::new([Ok(()), Ok(()), Ok(()), Ok(())]);
    let error = rendered.publish(&sink).unwrap_err();
    assert_eq!(error.to_string(), "failures in the report: 1");
    assert_eq!(
        &*sink.publications(),
        [
            Publication::File("report.json".to_owned(), rendered.report_json),
            Publication::File("summary.md".to_owned(), rendered.summary.clone()),
            Publication::File("perf-snapshot.json".to_owned(), rendered.snapshot_json),
            Publication::Summary(rendered.summary),
        ]
    );
}

#[test]
fn nightly_publishes_failed_job_names_and_stops_on_a_sink_error() {
    let rendered = report(
        Pipeline::Nightly,
        r#"{"gate":{"result":"success","outputs":{"run":"false"}},"corpora":{"result":"failure"},"memory":{"result":"cancelled"}}"#,
    );
    let sink = MemoryReportSink::new([Ok(()), Ok(()), Ok(()), Ok(()), Ok(())]);
    assert!(rendered.publish(&sink).is_err());
    assert_eq!(
        sink.publications().last(),
        Some(&Publication::FailedJobs("corpora memory".to_owned()))
    );
    let sink = MemoryReportSink::new([Ok(()), Err(anyhow::anyhow!("write failed"))]);
    assert_eq!(
        rendered.publish(&sink).unwrap_err().to_string(),
        "write failed"
    );
    assert_eq!(sink.publications().len(), 2);
}

#[derive(clap::Parser)]
struct ReportCommand {
    #[command(subcommand)]
    command: ReportCommandKind,
}

#[derive(clap::Subcommand)]
enum ReportCommandKind {
    Ci(vlie_xtask_core::report::CiReportArgs),
    Nightly(vlie_xtask_core::report::NightlyReportArgs),
    Release(vlie_xtask_core::report::ReleaseReportArgs),
}

struct CommandCase {
    pipeline: Pipeline,
    args: Vec<&'static str>,
    needs: &'static str,
    run: Run,
    fails: bool,
}

fn command_case(label: &str) -> CommandCase {
    match label {
        "ci" => CommandCase {
            pipeline: Pipeline::Ci,
            args: vec![
                "ci",
                "--commit",
                "abc",
                "--run-id",
                "7",
                "--server-url",
                "https://github.com",
                "--repository",
                "o/r",
                "--event",
                "",
            ],
            needs: r#"{"binaries":{"result":"skipped"}}"#,
            run: Run {
                commit: Some("abc".into()),
                id: Some("7".into()),
                url: Some("https://github.com/o/r/actions/runs/7".into()),
                ..Run::default()
            },
            fails: false,
        },
        "nightly" => CommandCase {
            pipeline: Pipeline::Nightly,
            args: vec!["nightly"],
            needs: r#"{"gate":{"result":"success","outputs":{"run":"false"}},"corpora":{"result":"failure"},"memory":{"result":"cancelled"}}"#,
            run: Run {
                commit: Some("def".into()),
                id: Some("8".into()),
                url: Some("https://enterprise.example/team/project/actions/runs/8".into()),
                event: Some("schedule".into()),
                ..Run::default()
            },
            fails: true,
        },
        "prepare" => CommandCase {
            pipeline: Pipeline::Prepare,
            args: vec![
                "release",
                "--stage",
                "prepare",
                "--run-id",
                "9",
                "--repository",
                "o/r",
                "--event",
                "workflow_dispatch",
            ],
            needs: r#"{"build":{"result":"skipped"},"packaging":{"result":"skipped"}}"#,
            run: Run {
                id: Some("9".into()),
                event: Some("workflow_dispatch".into()),
                ..Run::default()
            },
            fails: false,
        },
        "release" => CommandCase {
            pipeline: Pipeline::Release,
            args: vec![
                "release",
                "--stage",
                "release",
                "--commit",
                "",
                "--run-id",
                "",
                "--event",
                "",
                "--server-url",
                "https://github.com",
                "--repository",
                "o/r",
            ],
            needs: "{",
            run: Run::default(),
            fails: true,
        },
        _ => panic!("unknown pipeline"),
    }
}

/// The public commands and the in-memory publication port produce the same
/// files and workflow outputs, including a failed report's saved results.
#[test]
fn directory_and_memory_sinks_publish_the_same_reports_for_every_command() {
    use clap::Parser;
    use serde_json::Value;
    use std::{fs, process::Command};
    use vlie_xtask_core::report;

    const CHILD: &str = "VLIE_TEST_REPORT_PUBLICATION_CHILD";
    if let Ok(label) = std::env::var(CHILD) {
        let case = command_case(&label);
        let mut args = vec!["report"];
        args.extend(case.args);
        args.extend([
            "--artifacts",
            "artifacts",
            "--needs",
            case.needs,
            "--previous",
            "absent.json",
            "--out",
            "output/reports",
        ]);
        let result = match ReportCommand::parse_from(args).command {
            ReportCommandKind::Ci(args) => report::ci(&args),
            ReportCommandKind::Nightly(args) => report::nightly(&args),
            ReportCommandKind::Release(args) => report::release(&args),
        };
        assert_eq!(result.is_err(), case.fails, "{result:?}");
        return;
    }
    for label in ["ci", "nightly", "prepare", "release"] {
        let case = command_case(label);
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir(root.join("artifacts")).unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "report_publication::directory_and_memory_sinks_publish_the_same_reports_for_every_command"])
            .current_dir(root).env(CHILD, label)
            .env("GITHUB_STEP_SUMMARY", root.join("step-summary.md"))
            .env("GITHUB_OUTPUT", root.join("step-output.txt"));
        for name in [
            "GITHUB_SHA",
            "GITHUB_RUN_ID",
            "GITHUB_EVENT_NAME",
            "GITHUB_REPOSITORY",
            "GITHUB_SERVER_URL",
            "NEEDS_JSON",
        ] {
            command.env_remove(name);
        }
        if label == "nightly" {
            command
                .env("GITHUB_SHA", "def")
                .env("GITHUB_RUN_ID", "8")
                .env("GITHUB_EVENT_NAME", "schedule")
                .env("GITHUB_REPOSITORY", "team/project")
                .env("GITHUB_SERVER_URL", "https://enterprise.example");
        }
        let before = jiff::Timestamp::now();
        let child = command.output().unwrap();
        let after = jiff::Timestamp::now();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{label}: {child:?}"
        );
        let output = root.join("output/reports");
        let report_text = fs::read_to_string(output.join("report.json")).unwrap();
        let report_json: Value = serde_json::from_str(&report_text).unwrap();
        let actual: Run = serde_json::from_value(report_json["run"].clone()).unwrap();
        let timestamp: jiff::Timestamp = actual.time.parse().unwrap();
        assert_eq!(
            timestamp.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
            actual.time
        );
        assert!(
            (before.as_second()..=after.as_second()).contains(&timestamp.as_second()),
            "{actual:?}"
        );
        let expected_run = Run {
            time: actual.time.clone(),
            ..case.run
        };
        assert_eq!(actual, expected_run, "{label}");

        let mut memory = MemoryFiles::default();
        memory.directory(Path::new("artifacts"));
        let expected = render(
            &memory,
            ReportInput {
                pipeline: case.pipeline,
                run: expected_run,
                artifacts: Path::new("artifacts"),
                needs: case.needs,
                previous: Some(Path::new("absent.json")),
            },
        )
        .unwrap();
        let sink = MemoryReportSink::new((0..5).map(|_| Ok(())));
        assert_eq!(expected.publish(&sink).is_err(), case.fails);
        let publications = sink.publications();
        assert_eq!(fs::read_dir(&output).unwrap().count(), 3);
        for publication in publications.iter() {
            match publication {
                Publication::File(name, text) => {
                    assert_eq!(fs::read_to_string(output.join(name)).unwrap(), *text);
                }
                Publication::Summary(text) => assert_eq!(
                    fs::read_to_string(root.join("step-summary.md")).unwrap(),
                    format!("{text}\n")
                ),
                Publication::FailedJobs(names) => assert_eq!(
                    fs::read_to_string(root.join("step-output.txt")).unwrap(),
                    format!("failed={names}\n")
                ),
            }
        }
        assert_eq!(
            root.join("step-output.txt").exists(),
            case.pipeline == Pipeline::Nightly
        );
        if case.pipeline == Pipeline::Nightly {
            assert_eq!(
                fs::read_to_string(root.join("step-output.txt")).unwrap(),
                "failed=corpora memory\n"
            );
        }
    }
}
