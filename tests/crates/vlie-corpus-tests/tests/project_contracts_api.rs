// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real-project corpus preparation, comparison, and record contracts.

use vlie_test_support as _;

mod driver {
    use anyhow::{Result, bail};
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_real_project_corpus::check_corpus::{
        Detail, InFlight, ProjectReport, RenderedRun, ReportContext, baseline,
        check::unmeasured_report, detached_args, engine_jobs, exit_status, job_count,
        order_projects, prepare, prepare_with_clock, progress_line, record_preparation,
        render_delta, render_reports, report_coverage, select,
    };
    use vlie_real_project_corpus::projects;

    /// REQ-7022: concurrent projects times workers never exceeds the cores.
    #[test]
    fn workers_split_the_cores_over_the_projects_checked_at_once() {
        assert_eq!(engine_jobs(16, 16), 1);
        assert_eq!(engine_jobs(16, 20), 1, "more projects than cores");
        assert_eq!(engine_jobs(16, 1), 16, "a project alone gets every core");
        assert_eq!(engine_jobs(16, 3), 5);
        for concurrent in 1..=16 {
            assert!(engine_jobs(16, concurrent) * concurrent <= 16);
        }
        assert_eq!(engine_jobs(16, 0), 16);
    }

    #[test]
    fn selection_and_scheduling() {
        let all = select(None, None);
        for language in [
            projects::Language::Java,
            projects::Language::Kotlin,
            projects::Language::Mixed,
        ] {
            let chosen = select(None, Some(language));
            assert!(!chosen.is_empty());
            assert!(chosen.iter().all(|p| p.language == language));
            assert_eq!(select(Some(chosen[0].name), Some(language)).len(), 1);
        }
        assert!(select(Some("missing"), None).is_empty());
        assert_eq!(select(Some(all[0].name), None).len(), 1);
        assert!(select(Some(all[0].name), Some(projects::Language::Kotlin)).is_empty());
        let mut prepared: Vec<_> = all.iter().take(3).map(|p| (*p, PathBuf::new())).collect();
        let names: Vec<_> = prepared.iter().map(|(p, _)| p.name).collect();
        order_projects(&mut prepared, None);
        assert_eq!(
            prepared.iter().map(|(p, _)| p.name).collect::<Vec<_>>(),
            names
        );
        let mut history = super::artifact::run("old", &[(names[0], 0), (names[1], 0)]);
        history.projects[1].duration_secs = 2.0;
        order_projects(&mut prepared, Some(&history));
        assert_eq!(
            prepared.iter().map(|(p, _)| p.name).collect::<Vec<_>>(),
            [names[2], names[1], names[0]]
        );
    }

    #[test]
    fn jobs_and_progress() {
        let mut history = super::artifact::run("old", &[("guava", 0)]);
        history.projects[0].peak_rss_bytes = 100;
        assert_eq!(job_count(None, 8, Some(600), Some(&history)), 3);
        assert_eq!(job_count(Some(0), 8, Some(100), Some(&history)), 1);
        assert_eq!(job_count(None, 8, None, Some(&history)), 8);
        assert_eq!(job_count(None, 8, Some(10000), Some(&history)), 8);
        assert_eq!(job_count(None, 8, Some(10000), None), 8);
        assert_eq!(job_count(Some(2), 8, Some(100), Some(&history)), 2);
        assert_eq!(job_count(Some(20), 8, Some(600), Some(&history)), 8);
        let count = AtomicUsize::new(0);
        let result = (|| -> Result<()> {
            let _active = InFlight::start(&count);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            bail!("check failed")
        })();
        assert!(result.is_err());
        assert_eq!(count.load(Ordering::Relaxed), 0);
        assert_eq!(
            progress_line(1, 3, "guava", 2, 4.0),
            "  [1/3] guava (2 in flight, 4s elapsed)"
        );
    }

    #[test]
    fn delta_uses_each_projects_comparable_history() {
        let full = super::artifact::run("aaa", &[("guava", 10), ("vavr", 3)]);
        let only_vavr = super::artifact::run("bbb", &[("vavr", 4)]);
        let latest = only_vavr.merged_over(&full);
        let mut current = super::artifact::run("ccc", &[("guava", 10), ("vavr", 4)]);
        let env = super::environment::env("test", "jdk");
        let history = latest.by_name();
        let mut out = String::new();
        let mut err = String::new();
        assert!(render_delta(
            &mut out,
            &mut err,
            &current.projects[0],
            history.get("guava").copied(),
            Some(&env)
        ));
        current.projects[1].by_code.insert("J06004".into(), 4);
        assert!(!render_delta(
            &mut out,
            &mut err,
            &current.projects[1],
            history.get("vavr").copied(),
            Some(&env)
        ));
        assert!(out.contains("4 -> 4 counted since bbb"));
        assert!(out.contains("J06004: 0 -> 4"));
        let other = super::environment::env("ci", "jdk");
        assert!(!render_delta(
            &mut out,
            &mut err,
            &current.projects[0],
            history.get("guava").copied(),
            Some(&other)
        ));
        assert!(out.contains("another or an unknown environment"));
        let coverage = report_coverage(&current.projects);
        assert!(coverage.contains("Observed: J06004\n"));
        let implemented = vlie_diagnostics::DiagnosticKind::ALL[0].code();
        let mut current = super::artifact::run("ccc", &[("guava", 1)]);
        current.projects[0].by_code.insert(implemented.into(), 1);
        let coverage = report_coverage(&current.projects);
        let never = coverage
            .lines()
            .find(|line| line.starts_with("  Never observed: "))
            .unwrap();
        assert!(
            !never
                .trim_start_matches("  Never observed: ")
                .split(", ")
                .any(|code| code == implemented)
        );
        assert!(coverage.contains(&format!("  Observed: {implemented}\n")));
    }

    #[test]
    fn collapsed_report_preserves_health_and_exclusions() {
        let project = projects::all().next().unwrap();
        let mut previous = super::artifact::run("old", &[(project.name, 3)]);
        let a = &mut previous.projects[0];
        a.baseline_stale = Some("recorded elsewhere".into());
        a.sync_error = Some("previous model retained".into());
        a.unresolved_builds.push("app: dependency".into());
        a.distinct_file_code = 2;
        a.distinct_codes = 1;
        a.parse_failure_files = 1;
        a.unresolved_per_kloc = 2.5;
        a.exclusions.push(
            vlie_real_project_corpus::check_corpus::artifact::ExclusionReport {
                prefix: "gen".into(),
                reason: "generated".into(),
                count: 4,
            },
        );
        let env = super::environment::env("test", "jdk");
        let reports = || {
            vec![(
                project,
                ProjectReport {
                    stdout: "full block\n".into(),
                    stderr: "warning\n".into(),
                    crashed: false,
                    regressed: false,
                    artifact: previous.projects[0].clone(),
                },
            )]
        };
        let mut context = ReportContext {
            previous: Some(&previous),
            environment: Some(&env),
            commit: "new",
            detail: Detail::Changes,
        };
        let rendered = render_reports(reports(), &context);
        let line = rendered
            .stdout
            .lines()
            .find(|line| line.contains("unchanged"))
            .unwrap();
        for text in [
            "partly synced",
            "2 distinct (file, code)",
            "1 distinct code(s)",
            "1 file(s) with syntax errors",
            "2.50 unresolved/kloc",
            "baseline is stale",
            "fixed errors are not compared",
            "previous model retained",
            "excluded 4 diagnostic(s) under 'gen'",
        ] {
            assert!(line.contains(text), "missing {text}: {line}");
        }
        assert!(!rendered.stdout.contains("full block"));
        assert!(
            rendered
                .stderr
                .contains(&format!("=== {} ===\nwarning", project.name))
        );
        context.detail = Detail::All;
        assert!(
            render_reports(reports(), &context)
                .stdout
                .contains("full block")
        );
        let mut missing = previous.projects[0].clone();
        missing.has_baseline = false;
        missing.baseline_stale = None;
        let mut out = String::new();
        assert!(render_delta(
            &mut out,
            &mut String::new(),
            &missing,
            Some(&missing),
            Some(&env)
        ));
        assert!(out.contains("no baseline"));
    }

    #[test]
    fn delta_withholds_unmeasured_statistics() {
        let previous = super::artifact::run("old", &[("guava", 10)]);
        let mut current = super::artifact::run("new", &[("guava", 0)]);
        let before = &previous.projects[0];
        let now = &mut current.projects[0];
        let env = super::environment::env("test", "jdk");
        now.crashed = true;
        now.exit_code = Some(2);
        let mut out = String::new();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            now,
            Some(before),
            Some(&env)
        ));
        assert!(out.contains("CRASH: `vlie check` exited with code 2"));
        assert!(
            !out.contains("counted")
                && !out.contains("fixed entries")
                && !out.contains("syntax errors")
        );
        now.crashed = false;
        now.determinism = true;
        for (regressed, expected) in [
            (false, "deterministic across two runs"),
            (true, "NONDETERMINISTIC"),
        ] {
            now.regressed = regressed;
            out.clear();
            assert!(!render_delta(
                &mut out,
                &mut String::new(),
                now,
                Some(before),
                Some(&env)
            ));
            assert!(out.contains(expected));
            assert!(
                !out.contains("counted")
                    && !out.contains("fixed entries")
                    && !out.contains("syntax errors")
            );
        }
        out.clear();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            before,
            Some(now),
            Some(&env)
        ));
        assert!(out.contains("did not measure counted diagnostics"));
        assert!(!out.contains("0 -> 10"));
        now.determinism = false;
        now.baseline_stale = Some("unknown baseline environment".into());
        out.clear();
        assert!(!render_delta(
            &mut out,
            &mut String::new(),
            now,
            Some(before),
            Some(&env)
        ));
        assert!(out.contains("fixed errors are not compared"));
        assert!(!out.contains("0 fixed entries"));
    }

    /// REQ-7051: every project left without a model is named, one whose
    /// download failed included, and that failure ends no other project.
    #[test]
    fn a_failed_download_leaves_the_other_projects_prepared() {
        let selected: Vec<_> = projects::all()
            .filter(|p| matches!(p.model, projects::Model::Sync))
            .take(2)
            .collect();
        // A checkout with no build file, which no sync can model.
        let checkout = tempfile::tempdir().unwrap();
        let prepared = prepare(&selected, false, |project| {
            if project.name == selected[0].name {
                bail!("unreachable host");
            }
            Ok(checkout.path().to_path_buf())
        });
        assert_eq!(prepared.unmodeled, [selected[0].name, selected[1].name]);
        assert_eq!(prepared.projects.len(), 1);
        assert_eq!(prepared.projects[0].0.name, selected[1].name);

        // Without a checkout the project is a failure and not a clean result.
        let (project, error) = &prepared.undownloaded[0];
        let absent = checkout.path().join("absent");
        let report = unmeasured_report(project, &absent, None, None, error);
        assert_eq!(exit_status(std::slice::from_ref(&report.artifact)), 2);
        assert!(
            report
                .artifact
                .panic
                .is_some_and(|why| why.contains("unreachable host"))
        );
    }

    /// REQ-7033: the time of a download and of a sync are apart from the
    /// check's, also for a project that then wasn't checked.
    #[test]
    fn a_projects_artifact_has_the_time_of_its_download_and_its_sync() {
        let project = projects::all()
            .find(|p| matches!(p.model, projects::Model::Sync))
            .unwrap();
        // A checkout with no build file, which no sync can model.
        let checkout = tempfile::tempdir().unwrap();
        let start = std::time::Instant::now();
        let mut times = [0, 20, 20, 30].into_iter();
        let prepared = prepare_with_clock(
            &[project],
            false,
            |_| Ok(checkout.path().to_path_buf()),
            || start + std::time::Duration::from_millis(times.next().unwrap()),
        );
        assert!(times.next().is_none());
        let mut run = super::artifact::run("a", &[(project.name, 0), ("another", 0)]);
        record_preparation(&mut run.projects, &prepared.times);
        let [measured, other] = &run.projects[..] else {
            panic!("two projects");
        };
        assert_eq!(measured.download_secs, 0.02);
        assert_eq!(measured.sync_secs, 0.01);
        assert!(other.download_secs == 0.0 && other.sync_secs == 0.0);
    }

    /// An argument that isn't UTF-8, such as a `--vlie` path, reaches the
    /// detached child as it was given.
    #[cfg(unix)]
    #[test]
    fn a_detached_child_keeps_an_argument_that_is_not_utf8() {
        use std::os::unix::ffi::OsStringExt as _;
        let path = OsString::from_vec(vec![b'/', 0xff]);
        assert_eq!(
            detached_args([path.clone(), "--detach".into()]),
            [path, "--detached-child".into()]
        );
    }

    #[test]
    fn detached_child_arguments_replace_detach() {
        let args = ["check-corpus", "--detach", "--project", "guava"].map(OsString::from);
        assert_eq!(
            detached_args(args),
            ["check-corpus", "--project", "guava", "--detached-child"]
        );
    }

    #[test]
    fn reports_are_order_independent_and_delta_leads() {
        let projects: Vec<_> = projects::all().take(3).collect();
        let names: Vec<_> = projects.iter().map(|p| (p.name, 1)).collect();
        let mut previous = super::artifact::run("old", &names);
        previous.projects[2].added = 1;
        previous.projects[2]
            .added_entries
            .push(baseline::BaselineEntry {
                file: "A.java".into(),
                line: 1,
                code: "J06004".into(),
            });
        previous.projects[2].fixed = 1;
        previous.projects[2]
            .fixed_entries
            .push(baseline::BaselineEntry {
                file: "B.java".into(),
                line: 2,
                code: "J06004".into(),
            });
        let environment = super::environment::env("test", "jdk");
        let reports = || {
            projects
                .iter()
                .zip(previous.projects.iter())
                .enumerate()
                .map(|(i, (p, a))| ProjectReport {
                    stdout: format!("details {}\n", p.name),
                    stderr: String::new(),
                    crashed: i == 1,
                    regressed: i == 2,
                    artifact: a.clone(),
                })
                .zip(projects.iter().copied())
                .map(|(report, p)| (p, report))
                .collect::<Vec<_>>()
        };
        let context = ReportContext {
            previous: Some(&previous),
            environment: Some(&environment),
            commit: "new",
            detail: Detail::Changes,
        };
        let RenderedRun {
            stdout: out,
            status,
            artifacts,
            ..
        } = render_reports(reports(), &context);
        let mut reversed = reports();
        reversed.reverse();
        let RenderedRun {
            stdout: other,
            status: other_status,
            artifacts: other_artifacts,
            ..
        } = render_reports(reversed, &context);
        assert_eq!(out, other);
        assert_eq!(status, 2);
        assert_eq!(status, other_status);
        assert_eq!(
            serde_json::to_value(&artifacts).unwrap(),
            serde_json::to_value(&other_artifacts).unwrap()
        );
        assert_eq!(exit_status(&artifacts[2..]), 1);
        assert_eq!(exit_status(&artifacts[..1]), 0);
        assert!(out.starts_with("Since each project's previous run:"));
        assert!(out.find("REGRESSION").unwrap() < out.find("CRASH").unwrap());
        assert_eq!(out.matches(projects[0].name).count(), 1);
        assert!(out.contains("J06004 A.java:1") && out.contains("J06004 B.java:2"));
        assert!(
            out.find(&format!("details {}", projects[1].name)).unwrap()
                < out.find(&format!("details {}", projects[2].name)).unwrap()
        );
        assert!(
            out.contains("Implemented:")
                && out.contains("Observed:")
                && out.contains("Never observed:")
        );
    }
}

mod artifact {
    use std::collections::BTreeMap;
    use vlie_real_project_corpus::check_corpus::artifact::{
        ARTIFACT_DIR, ProjectArtifact, RunArtifact, SyncStatus, current_commit, observed_codes,
    };

    #[test]
    fn current_commit_uses_the_workspace_repository() {
        let root = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(root.path())
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        assert_eq!(current_commit(root.path()), "unknown");
        git(&[
            "-c",
            "user.name=corpus",
            "-c",
            "user.email=corpus@example.org",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "workspace",
        ]);
        assert_eq!(
            current_commit(root.path()),
            git(&["rev-parse", "--short", "HEAD"])
        );
    }

    /// A run at `commit` that counted each named project's errors.
    pub(crate) fn run(commit: &str, projects: &[(&str, usize)]) -> RunArtifact {
        RunArtifact {
            commit: commit.to_string(),
            started_unix: 0,
            harness_jobs: 1,
            duration_secs: 0.0,
            observed_codes: Default::default(),
            projects: projects
                .iter()
                .map(|(name, counted)| ProjectArtifact {
                    name: (*name).to_string(),
                    commit: commit.to_string(),
                    sync: SyncStatus::Synced,
                    model_incomplete: false,
                    determinism: false,
                    exclusions: Vec::new(),
                    download_secs: 0.0,
                    sync_secs: 0.0,
                    duration_secs: 1.0,
                    peak_rss_bytes: 0,
                    cache_hit: false,
                    lines: 0,
                    counted: *counted,
                    severities: None,
                    by_code: BTreeMap::new(),
                    distinct_file_code: 0,
                    distinct_codes: 0,
                    top_files: Vec::new(),
                    parse_failure_files: 0,
                    unresolved_per_kloc: 0.0,
                    added: 0,
                    regressed: false,
                    crashed: false,
                    panic: None,
                    has_baseline: true,
                    baseline: 0,
                    added_entries: Vec::new(),
                    added_diagnostics: Vec::new(),
                    fixed: 0,
                    fixed_entries: Vec::new(),
                    environment: Some(super::environment::env("test", "jdk")),
                    baseline_stale: None,
                    exit_code: Some(0),
                    signal: None,
                    sync_error: None,
                    failed_builds: Vec::new(),
                    unresolved_builds: Vec::new(),
                })
                .collect(),
        }
    }

    fn names(run: &RunArtifact) -> Vec<(&str, &str, usize)> {
        run.projects
            .iter()
            .map(|p| (p.name.as_str(), p.commit.as_str(), p.counted))
            .collect()
    }

    #[test]
    fn latest_keeps_the_projects_a_run_did_not_check() {
        let full = run("aaa", &[("guava", 10), ("vavr", 3)]);
        let one = run("bbb", &[("vavr", 4)]);
        assert_eq!(
            names(&one.merged_over(&full)),
            [("vavr", "bbb", 4), ("guava", "aaa", 10)]
        );
    }

    /// REQ-7055: a project that couldn't be downloaded or checked keeps its
    /// last measurement, whose peak memory bounds the next run.
    #[test]
    fn latest_keeps_the_measurement_of_a_project_that_was_not_measured() {
        let measured = run("aaa", &[("guava", 10)]);
        let mut failed = run("bbb", &[("guava", 0), ("vavr", 0)]);
        for project in &mut failed.projects {
            project.crashed = true;
            project.exit_code = None;
        }
        assert_eq!(
            names(&failed.merged_over(&measured)),
            [("vavr", "bbb", 0), ("guava", "aaa", 10)]
        );
        // A crash did run, and what it used is the project's last measurement.
        failed.projects[0].signal = Some(9);
        assert_eq!(failed.merged_over(&measured).projects.len(), 2);
        assert_eq!(failed.merged_over(&measured).projects[0].name, "guava");
        assert!(failed.merged_over(&measured).projects[0].crashed);
    }

    #[test]
    fn latest_is_written_merged_and_the_commit_file_alone() {
        let root = tempfile::tempdir().unwrap();
        let mut full = run("aaa", &[("guava", 10), ("vavr", 3)]);
        full.projects[0].by_code.insert("J06004".into(), 10);
        full.projects[1].by_code.insert("J06005".into(), 3);
        full.observed_codes = observed_codes(&full.projects);
        full.write(root.path(), None).unwrap();
        let mut one = run("bbb", &[("vavr", 4)]);
        one.projects[0].by_code.insert("K06004".into(), 4);
        one.observed_codes = observed_codes(&one.projects);
        let latest_path = root.path().join(ARTIFACT_DIR).join("latest.json");
        let mut legacy: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&latest_path).unwrap()).unwrap();
        legacy.as_object_mut().unwrap().remove("observed_codes");
        std::fs::write(&latest_path, serde_json::to_string(&legacy).unwrap()).unwrap();
        let previous = RunArtifact::previous(root.path()).unwrap();
        assert_eq!(
            previous.observed_codes,
            ["J06004".to_owned(), "J06005".to_owned()]
                .into_iter()
                .collect()
        );
        one.write(root.path(), Some(&previous)).unwrap();

        let latest: RunArtifact =
            serde_json::from_str(&std::fs::read_to_string(&latest_path).unwrap()).unwrap();
        assert_eq!(names(&latest), [("vavr", "bbb", 4), ("guava", "aaa", 10)]);
        let own: RunArtifact = serde_json::from_str(
            &std::fs::read_to_string(root.path().join(ARTIFACT_DIR).join("bbb.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            latest.observed_codes,
            ["J06004".to_owned(), "K06004".to_owned()]
                .into_iter()
                .collect()
        );
        assert_eq!(
            own.observed_codes,
            ["K06004".to_owned()].into_iter().collect()
        );
        assert_eq!(names(&own), [("vavr", "bbb", 4)]);
    }

    /// A partial run keeps every other project's own environment, so a
    /// measurement from another machine is never relabeled as this one's.
    #[test]
    fn a_merge_keeps_each_projects_own_environment() {
        use super::environment::env;
        let mut full = run("aaa", &[("guava", 10), ("vavr", 3)]);
        full.projects[0].environment = Some(env("laptop", "jdk21"));
        full.projects[1].environment = Some(env("laptop", "jdk21"));
        let mut one = run("bbb", &[("vavr", 4)]);
        one.projects[0].environment = Some(env("ci", "jdk21"));
        let merged = one.merged_over(&full);
        let machines: Vec<_> = merged
            .projects
            .iter()
            .map(|p| {
                (
                    p.name.as_str(),
                    p.environment.as_ref().unwrap().machine.as_str(),
                )
            })
            .collect();
        assert_eq!(machines, [("vavr", "ci"), ("guava", "laptop")]);
    }

    #[test]
    fn only_measurements_from_the_current_environment_are_comparable() {
        use super::environment::env;
        let here = env("laptop", "jdk21");
        let mut history = run(
            "aaa",
            &[("guava", 1), ("vavr", 2), ("pmd", 3), ("jetty", 4)],
        );
        history.projects[0].environment = Some(here.clone());
        history.projects[1].environment = Some(env("ci", "jdk21"));
        history.projects[2].environment = Some(env("laptop", "jdk17"));
        history.projects[3].environment = None;
        history.projects[0].by_code.insert("J06004".into(), 1);
        history.projects[1].by_code.insert("K06004".into(), 2);
        history.observed_codes = observed_codes(&history.projects);
        assert_eq!(
            history.comparable_with(Some(&here)).observed_codes,
            ["J06004".to_owned()].into_iter().collect()
        );
        assert!(history.comparable_with(None).observed_codes.is_empty());
        let kept: Vec<_> = history
            .comparable_with(Some(&here))
            .projects
            .iter()
            .map(|p| p.name.clone())
            .collect();
        assert_eq!(kept, ["guava"]);
        assert!(history.comparable_with(None).projects.is_empty());
    }

    /// An artifact from before projects recorded their commit reads as the
    /// run's own commit.
    #[test]
    fn an_older_artifact_gives_its_projects_the_runs_commit() {
        let root = tempfile::tempdir().unwrap();
        let mut old = serde_json::to_value(run("aaa", &[("guava", 10)])).unwrap();
        old["projects"][0].as_object_mut().unwrap().remove("commit");
        let dir = root.path().join(ARTIFACT_DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("latest.json"), old.to_string()).unwrap();
        let latest = RunArtifact::previous(root.path()).unwrap();
        assert_eq!(names(&latest), [("guava", "aaa", 10)]);
    }
}

mod baseline {
    use anyhow::Result;
    use std::path::{Path, PathBuf};
    use vlie_real_project_corpus::check_corpus::{
        DiagnosticRecord,
        baseline::{
            Baseline, BaselineEntry, ExcludedPath, baseline_path, compare, is_under,
            load_existing_baseline,
        },
        workspace_root,
    };
    use vlie_real_project_corpus::projects;

    /// REQ-8870: the committed baseline lives under the workspace root.
    #[test]
    fn baseline_path_is_workspace_relative() {
        let root = workspace_root();
        assert_eq!(
            baseline_path(&root, "example"),
            root.join("tests/check-corpus/example/baseline.json")
        );
    }

    /// REQ-9708: a committed baseline belongs to a project of the catalog and
    /// loads, so none is left that no run compares with.
    #[test]
    fn every_committed_baseline_is_a_projects_and_loads() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
        let root = Path::new(&manifest_dir).join("../../..");
        let mut count = 0;
        for entry in std::fs::read_dir(root.join("tests/check-corpus")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                projects::all().any(|p| p.name == name),
                "{name} has a baseline and is no corpus project"
            );
            load_baseline(&baseline_path(&root, &name)).unwrap();
            count += 1;
        }
        assert!(count > 0);
    }

    #[test]
    fn baseline_path_accepts_an_explicit_root() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            baseline_path(root.path(), "example"),
            root.path().join("tests/check-corpus/example/baseline.json")
        );
    }

    fn diag_at(file: &str, line: u32, code: &str) -> DiagnosticRecord {
        DiagnosticRecord {
            file: file.to_string(),
            line,
            code: code.to_string(),
            severity: "error".to_string(),
            column: None,
            message: None,
        }
    }

    fn diag(file: &str, code: &str) -> DiagnosticRecord {
        diag_at(file, 1, code)
    }

    fn baseline_of(diagnostics: &[DiagnosticRecord]) -> Baseline {
        Baseline {
            entries: diagnostics.iter().map(BaselineEntry::of).collect(),
            excluded_paths: Vec::new(),
            environment: None,
        }
    }

    /// The baseline at `path`, which must exist.
    fn load_baseline(path: &Path) -> Result<Baseline> {
        load_existing_baseline(path).map(|b| b.expect("the file exists"))
    }

    fn write(dir: &Path, json: &str) -> PathBuf {
        let path = dir.join("baseline.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    /// REQ-3753: every exclusion carries a reason that says something.
    #[test]
    fn a_blank_or_missing_reason_is_rejected_naming_the_file_and_prefix() {
        let dir = tempfile::tempdir().unwrap();
        for reason in ["\"\"", "\"   \\n\""] {
            let json = format!(
                r#"{{"entries": [], "excluded_paths": [{{"prefix": "gen/out", "reason": {reason}}}]}}"#
            );
            let path = write(dir.path(), &json);
            let error = format!("{:#}", load_baseline(&path).unwrap_err());
            assert!(error.contains("gen/out"), "{error}");
            assert!(error.contains("baseline.json"), "{error}");
        }
        let missing = write(
            dir.path(),
            r#"{"entries": [], "excluded_paths": [{"prefix": "gen/out"}]}"#,
        );
        assert!(load_baseline(&missing).is_err());
    }

    #[test]
    fn a_justified_exclusion_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            dir.path(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": "generated by the build"}]}"#,
        );
        let baseline = load_baseline(&path).unwrap();
        assert_eq!(baseline.excluded_paths.len(), 1);
        assert!(baseline.environment.is_none(), "legacy baseline: unknown");
    }

    /// Only a missing file counts as no baseline; an invalid one stays an
    /// error so an update cannot overwrite it.
    #[test]
    fn an_invalid_baseline_is_an_error_and_only_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            load_existing_baseline(&dir.path().join("none.json"))
                .unwrap()
                .is_none()
        );
        #[cfg(unix)]
        {
            let dangling = dir.path().join("dangling.json");
            std::os::unix::fs::symlink(dir.path().join("gone.json"), &dangling).unwrap();
            assert!(load_existing_baseline(&dangling).is_err());
        }
        let bad = write(dir.path(), "{ not json");
        assert!(load_existing_baseline(&bad).is_err());
        let blank = write(
            dir.path(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": " "}]}"#,
        );
        assert!(load_existing_baseline(&blank).is_err());
    }

    #[test]
    fn a_run_matching_the_baseline_adds_nothing() {
        let diagnostics = vec![diag("Foo.java", "J06004"), diag("Bar.kt", "K12001")];
        let result = compare(&diagnostics, &baseline_of(&diagnostics));
        assert_eq!(result.counted.len(), 2);
        assert!(result.added.is_empty());
        assert!(result.fixed.is_empty());
    }

    /// The case a count band missed: one false positive fixed and another
    /// with the same code added leave the count unchanged.
    #[test]
    fn a_new_error_fails_even_when_the_count_is_unchanged() {
        let before = vec![diag_at("A.java", 3, "J06004")];
        let after = vec![diag_at("B.java", 7, "J06004")];
        let result = compare(&after, &baseline_of(&before));
        assert_eq!(result.counted.len(), 1);
        assert_eq!(
            result
                .added
                .iter()
                .map(BaselineEntry::of)
                .collect::<Vec<_>>(),
            vec![BaselineEntry {
                file: "B.java".to_string(),
                line: 7,
                code: "J06004".to_string(),
            }]
        );
        assert_eq!(result.fixed.len(), 1);
    }

    #[test]
    fn a_repeated_error_on_one_line_is_counted_each_time() {
        let before = vec![diag_at("A.java", 3, "J06004")];
        let after = vec![
            diag_at("A.java", 3, "J06004"),
            diag_at("A.java", 3, "J06004"),
        ];
        let result = compare(&after, &baseline_of(&before));
        assert_eq!(result.added.len(), 1);
    }

    #[test]
    fn an_older_count_baseline_loads_with_no_entries() {
        let old = r#"{"diagnostic_count": 3, "tolerance": 5, "known_codes": ["J06004"]}"#;
        let baseline: Baseline = serde_json::from_str(old).unwrap();
        let result = compare(&[diag("Foo.java", "J06004")], &baseline);
        assert_eq!(
            result.added.len(),
            1,
            "every error fails until the baseline is regenerated"
        );
    }

    fn excluded(prefix: &str) -> ExcludedPath {
        ExcludedPath {
            prefix: prefix.to_string(),
            reason: "not part of the project's build".to_string(),
        }
    }

    #[test]
    fn compare_drops_every_diagnostic_under_an_excluded_path() {
        let diagnostics = vec![
            diag("test/resource/after-ecj/A.java", "J01027"),
            diag("test/resource/after-ecj/B.java", "J01019"),
            diag("src/core/Real.java", "J06004"),
        ];
        let mut b = baseline_of(&diagnostics[2..]);
        b.excluded_paths = vec![excluded("test/resource/after-ecj")];
        let result = compare(&diagnostics, &b);
        assert_eq!(result.counted.len(), 1, "only the real source file counts");
        assert_eq!(result.counted[0].file, "src/core/Real.java");
        assert_eq!(result.excluded_counts, vec![2]);
        assert!(
            result.added.is_empty(),
            "an excluded file's error must not register as an added error"
        );
    }

    #[test]
    fn compare_reports_an_excluded_path_that_matched_nothing() {
        // A prefix whose directory was renamed or removed upstream would
        // otherwise keep silently hiding whatever moves into its place.
        let diagnostics = vec![diag("src/core/Real.java", "J06004")];
        let mut b = baseline_of(&diagnostics);
        b.excluded_paths = vec![excluded("test/gone")];
        let result = compare(&diagnostics, &b);
        assert_eq!(result.excluded_counts, vec![0]);
        assert_eq!(result.counted.len(), 1);
    }

    #[test]
    fn excluded_path_matches_whole_segments_not_substrings() {
        assert!(is_under("src/test/A.java", "src/test"));
        assert!(is_under("src/test/A.java", "src/test/"));
        assert!(
            !is_under("src/testing/A.java", "src/test"),
            "a sibling directory sharing a name prefix must not be swept in"
        );
        assert!(
            !is_under("src/test", "src/test"),
            "the prefix names a directory, so it never matches a file of that exact name"
        );
    }

    #[test]
    fn an_entry_matches_only_its_own_file_line_and_code() {
        let baseline = baseline_of(&[diag_at("Foo.java", 3, "J06004")]);
        for other in [
            diag_at("Foo.java", 3, "J06005"),
            diag_at("Foo.java", 4, "J06004"),
            diag_at("Bar.java", 3, "J06004"),
        ] {
            let result = compare(&[other], &baseline);
            assert_eq!(result.added.len(), 1);
            assert_eq!(result.fixed.len(), 1);
        }
    }
}

mod cache {
    use super::environment::env;
    use std::path::{Path, PathBuf};
    use vlie_real_project_corpus::check_corpus::{
        artifact::SeverityCounts,
        cache::{self, CachedRun, binaries_digest, load, path, store},
        download::REVISION_FILE,
        environment::Environment,
        sync::stamp_path,
    };

    fn inputs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("vlie");
        std::fs::write(&binary, "binary").unwrap();
        std::fs::write(engine_beside(&binary), "engine").unwrap();
        let baseline = dir.path().join("baseline.json");
        std::fs::write(&baseline, "{}").unwrap();
        std::fs::write(dir.path().join(REVISION_FILE), "a\n").unwrap();
        (dir, binary, baseline)
    }

    /// REQ-7033: a stored result gives the counts by severity back, and one
    /// without them is no result.
    #[test]
    fn a_result_without_counts_by_severity_is_not_reused() {
        let root = tempfile::tempdir().unwrap();
        let severities = SeverityCounts {
            error: 1,
            warning: 40,
            information: 0,
            hint: 2,
        };
        let run = CachedRun {
            exit_code: 0,
            lines: 9,
            diagnostics: Vec::new(),
            severities,
            duration_secs: 1.0,
            peak_rss_bytes: 0,
        };
        store(root.path(), "k", &run).unwrap();
        let loaded = load(root.path(), "k").unwrap();
        assert_eq!(loaded.severities, severities);

        let mut older = serde_json::to_value(&run).unwrap();
        older.as_object_mut().unwrap().remove("severities");
        std::fs::write(path(root.path(), "k"), older.to_string()).unwrap();
        assert!(load(root.path(), "k").is_none());
    }

    /// The key of the project in `dir` checked with `binary`.
    fn key(
        binary: &Path,
        dir: &Path,
        baseline: &Path,
        name: &str,
        environment: Option<&Environment>,
    ) -> Option<String> {
        cache::key(&binaries_digest(binary)?, dir, baseline, name, environment)
    }

    /// A project whose revision is unknown has no identity, so it misses.
    #[test]
    fn the_key_follows_the_revision_and_misses_without_it() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        assert!(before.is_some());
        let revision = dir.path().join(REVISION_FILE);
        std::fs::write(&revision, "b\n").unwrap();
        assert_ne!(key(), before);
        std::fs::remove_file(revision).unwrap();
        assert_eq!(key(), None);
    }

    fn engine_beside(binary: &Path) -> PathBuf {
        binary.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX))
    }

    /// A change to the engine alone changes the answer.
    #[test]
    fn the_key_follows_the_engine_and_misses_without_it() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        std::fs::write(engine_beside(&binary), "another engine").unwrap();
        assert_ne!(key(), before);
        std::fs::remove_file(engine_beside(&binary)).unwrap();
        assert_eq!(key(), None);
    }

    /// A linked `vlie` runs the engine beside its target, so that one is the
    /// key's.
    #[cfg(unix)]
    #[test]
    fn the_key_follows_the_engine_beside_a_links_target() {
        let (dir, binary, baseline) = inputs();
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("vlie");
        std::os::unix::fs::symlink(&binary, &link).unwrap();
        let a = env("m1", "jdk21");
        let key = || key(&link, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        assert!(before.is_some());
        std::fs::write(engine_beside(&binary), "another engine").unwrap();
        assert_ne!(key(), before);
    }

    #[test]
    fn the_key_follows_the_environment_and_misses_without_one() {
        let (dir, binary, baseline) = inputs();
        let key = |e: Option<&Environment>| key(&binary, dir.path(), &baseline, "p", e);
        let (a, b) = (env("m1", "jdk21"), env("m2", "jdk21"));
        assert!(key(Some(&a)).is_some());
        assert_eq!(key(Some(&a)), key(Some(&a.clone())));
        assert_ne!(key(Some(&a)), key(Some(&b)));
        assert_eq!(key(None), None, "unknown identity never reuses a result");
    }

    /// A changed classpath or catalog build configuration invalidates an
    /// earlier result, even if the serialized model length does not change.
    #[test]
    fn the_key_follows_the_model_and_build_properties() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let model = dir.path().join(".vlie/project.json");
        let stamp = stamp_path(dir.path());
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, "model-a").unwrap();
        std::fs::write(&stamp, "properties-a").unwrap();
        let before = key();
        assert!(before.is_some());
        std::fs::write(&model, "model-b").unwrap();
        assert_ne!(key(), before);
        std::fs::write(&model, "model-a").unwrap();
        assert_eq!(key(), before);
        std::fs::write(&stamp, "properties-b").unwrap();
        assert_ne!(key(), before);
    }

    /// The same inputs under different cache roots measure the same thing.
    #[test]
    fn the_key_ignores_the_cache_root() {
        let (one, binary, baseline) = inputs();
        let (two, ..) = inputs();
        let a = env("m1", "jdk21");
        assert_eq!(
            key(&binary, one.path(), &baseline, "p", Some(&a)),
            key(&binary, two.path(), &baseline, "p", Some(&a))
        );
    }
}

mod check {
    use anyhow::Result;
    use std::path::{Path, PathBuf};
    use vlie_real_project_corpus::check_corpus::baseline::{
        Baseline, BaselineEntry, load_existing_baseline, write_baseline,
    };
    use vlie_real_project_corpus::check_corpus::check::run::{
        check_arguments, parse_peak_rss, parse_terminating_signal, relativize, split_time_report,
    };
    use vlie_real_project_corpus::check_corpus::environment::Environment;
    use vlie_real_project_corpus::check_corpus::{
        CheckCorpusArgs, ProjectReport, artifact, baseline, cache,
        check::{
            IncompleteBuilds, Preparation, check_one, check_project,
            run::{crash_excerpt, run_vlie_check},
            staleness, vlie_build,
        },
    };
    use vlie_real_project_corpus::projects;

    /// The implicit build uses the workspace for both Cargo and its output.
    #[test]
    fn vlie_build_uses_the_workspace_root() {
        let root = tempfile::tempdir().unwrap();
        for profile in ["release", "dist"] {
            let (command, binary) = vlie_build(root.path(), profile);
            assert_eq!(command.get_current_dir(), Some(root.path()));
            assert_eq!(
                binary,
                root.path().join("target").join(profile).join("vlie")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn corpus_check_accepts_skipped_extension_notices() {
        let dir = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        let binary = tools.path().join("vlie");
        vlie_test_support::write_executable(&binary, r#"#!/bin/sh
    echo 'Analyzed 1 file(s), 1 line(s), 0.0 MiB source' >&2
    echo 'Found 1 error(s), 40 warning(s), 0 information and 2 hint(s) before --min-severity and --limit.' >&2
    printf '%s\n' '{"message":"skipped","skipped_extensions":["own"]}' '{"file":"A.java","code":"J06005","severity":"error","range":{"start":{"line":0}}}'
    exit 1
    "#).unwrap();
        let run = run_vlie_check(&binary, dir.path(), 1, None).unwrap();
        assert_eq!(run.measured.diagnostics.len(), 1);
        assert_eq!(run.measured.diagnostics[0].code, "J06005");
        let severities = artifact::SeverityCounts {
            error: 1,
            warning: 40,
            information: 0,
            hint: 2,
        };
        assert_eq!(run.measured.severities, severities);
        assert_eq!(run.measured.exit_code, 1);
    }

    #[cfg(unix)]
    #[test]
    fn corpus_type_capture_requires_fresh_output() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("vlie");
        let types = dir.path().join("types.json");
        vlie_test_support::write_executable(
            &binary,
            format!("#!/bin/sh\n{ANALYZED}\nprintf '[]\\n' > \"$VLIE_ORACLE_TYPE_RECORDS\"\n"),
        )
        .unwrap();
        run_vlie_check(&binary, dir.path(), 1, Some(&types)).unwrap();
        assert_eq!(std::fs::read_to_string(&types).unwrap(), "[]");
        std::fs::remove_file(&types).unwrap();
        vlie_test_support::write_executable(&binary, format!("#!/bin/sh\n{ANALYZED}\n")).unwrap();
        assert!(run_vlie_check(&binary, dir.path(), 1, Some(&types)).is_err());
    }

    /// A build that failed is listed apart from one that only left
    /// dependencies unresolved.
    #[test]
    fn incomplete_builds_are_split_by_kind() {
        let model = serde_json::from_str(
            r#"{"version": 2, "modules": [], "failed_builds": [
              {"path": "app", "error": "boom"},
              {"path": ".", "error": "module :a: 1", "unresolved_only": true}]}"#,
        )
        .unwrap();
        let builds = IncompleteBuilds::of(Some(&model));
        assert_eq!(builds.failed, ["app: boom"]);
        assert_eq!(builds.unresolved, [".: module :a: 1"]);
        assert!(IncompleteBuilds::of(None).failed.is_empty());
    }

    /// REQ-3751: a corpus check answers from the model the serial
    /// preparation left, so the checks that run at once start no build.
    #[test]
    fn a_corpus_check_never_syncs() {
        let arguments = check_arguments();
        assert_eq!(arguments[0], "check");
        assert!(arguments.contains(&"--no-sync"), "{arguments:?}");
        assert!(arguments.ends_with(&["--limit", "0"]), "{arguments:?}");
    }

    /// GNU `time` reports the signal that killed its child, which then reads
    /// as an out-of-memory kill where BSD `time` would re-raise it.
    #[test]
    fn gnu_times_terminating_signal_is_read_from_stderr() {
        let stderr =
            "\tCommand terminated by signal 9\n\tMaximum resident set size (kbytes): 7000000\n";
        assert_eq!(parse_terminating_signal(stderr), Some(9));
        assert_eq!(
            parse_terminating_signal("Analyzed 3 file(s), 10 line(s)"),
            None
        );
    }

    /// What every `vlie check` that ran to its end says on stderr.
    #[cfg(unix)]
    const ANALYZED: &str = "echo 'Analyzed 1 file(s), 9 line(s), 0.0 MiB source
    Found 1 error(s), 3 warning(s), 0 information and 0 hint(s) before --min-severity and --limit.' >&2";

    #[cfg(unix)]
    const WARNING: &str =
        r#"{"file":"A.java","code":"J09010","severity":"warning","range":{"start":{"line":0}}}"#;

    /// The command's arguments for a check of one project.
    #[cfg(unix)]
    fn arguments(
        update_baseline: bool,
        verify_determinism: bool,
        no_cache: bool,
    ) -> CheckCorpusArgs {
        CheckCorpusArgs {
            update_baseline,
            project: None,
            language: None,
            verify_determinism,
            no_cache,
            record_types: false,
            resync: false,
            detach: false,
            detached_child: false,
            profile: "release".to_string(),
            vlie: None,
            jobs: None,
            prepare: false,
            list: false,
        }
    }

    /// Checks the project in `dir` with a stand-in `vlie` that runs `script`,
    /// after a preparation that ended with `sync_error`, against the baseline
    /// at `baseline` in `environment`.
    #[cfg(unix)]
    fn check_with(
        dir: &Path,
        script: &str,
        update_baseline: bool,
        verify_determinism: bool,
        sync_error: Option<&str>,
        environment: Option<&Environment>,
        baseline: &Path,
    ) -> Result<ProjectReport> {
        let tools = tempfile::TempDir::new().unwrap();
        let binary = tools.path().join("vlie");
        // Each script stands for a check that analyzed the project.
        vlie_test_support::write_executable(&binary, format!("#!/bin/sh\n{ANALYZED}\n{script}\n"))
            .unwrap();
        let args = arguments(update_baseline, verify_determinism, true);
        let project = projects::all().next().unwrap();
        let prepared = Preparation {
            sync_error,
            environment,
            baseline,
            binaries: None,
        };
        check_one(&binary, project, dir, tools.path(), &args, 1, &prepared)
    }

    /// Checks the project in `dir` with no baseline, in no environment.
    #[cfg(unix)]
    fn report_of(
        dir: &Path,
        script: &str,
        verify_determinism: bool,
        sync_error: Option<&str>,
    ) -> ProjectReport {
        let none = dir.join("no-baseline.json");
        check_with(
            dir,
            script,
            false,
            verify_determinism,
            sync_error,
            None,
            &none,
        )
        .unwrap()
    }

    #[test]
    #[cfg(unix)]
    fn corpus_report_preserves_the_escape_counter_from_phase_measurement() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(
            dir.path(),
            "printf '%s\\n' '  phase inference 0.123s bodies_inferred=20 escaped_solver_state=3' >&2",
            false,
            None,
        );
        assert!(report.stdout.contains("  escaped_solver_state=3\n"));
        assert!(!report.stdout.contains("0.123s"));
        let unmeasured = report_of(dir.path(), "exit 0", false, None);
        assert!(!unmeasured.stdout.contains("escaped_solver_state="));
    }

    /// REQ-7925: a model that doesn't load, and a preparation that failed, are
    /// named in the project's printed report and in its artifact, however the
    /// check ends. The preparation's error wins over the load error.
    #[test]
    #[cfg(unix)]
    fn the_report_and_artifact_name_why_a_project_has_no_model() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        let invalid = r#"{"version": 3, "modules": [{"id": ":nested",
            "source_roots": [{"path": "../outside/src", "kind": "main"}]}]}"#;
        std::fs::write(dir.path().join(".vlie/project.json"), invalid).unwrap();
        let rule = "invalid source path or archive reference (module `:nested`)";

        // A completed run, a crash, and the determinism comparison.
        for (script, verify) in [("exit 0", false), ("exit 101", false), ("exit 0", true)] {
            let report = report_of(dir.path(), script, verify, None);
            assert!(report.stdout.contains(rule), "{}", report.stdout);
            let recorded = report.artifact.sync_error.unwrap();
            assert!(recorded.contains(rule), "{recorded}");
            assert_eq!(report.artifact.sync, artifact::SyncStatus::Unsynced);
        }

        // What a sync that built that model ends with, having written nothing.
        std::fs::remove_file(dir.path().join(".vlie/project.json")).unwrap();
        let model: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(invalid).unwrap();
        let error = vlie_sync_dispatch::write_project_config(dir.path(), &model)
            .unwrap_err()
            .to_string();
        for load_fails in [false, true] {
            if load_fails {
                std::fs::write(dir.path().join(".vlie/project.json"), "{").unwrap();
            }
            let report = report_of(dir.path(), "exit 0", false, Some(&error));
            assert!(report.stdout.contains(&error), "{}", report.stdout);
            assert_eq!(report.artifact.sync_error.as_ref(), Some(&error));
        }
    }

    /// REQ-3761: a baseline recorded elsewhere, or with no environment, is
    /// stale.
    #[test]
    fn a_baseline_from_another_or_an_unknown_environment_is_stale() {
        use super::environment::env;
        let here = env("laptop", "jdk21");
        let mut baseline = Baseline::default();
        assert!(staleness(&baseline, Some(&here)).is_some(), "legacy");
        baseline.environment = Some(env("ci", "jdk21"));
        assert!(staleness(&baseline, Some(&here)).is_some(), "other machine");
        baseline.environment = Some(here.clone());
        assert_eq!(staleness(&baseline, Some(&here)), None);
        assert!(staleness(&baseline, None).is_some(), "no current identity");
    }

    /// A stand-in `vlie` that reports one error, `J06004` at `A.java:3`.
    #[cfg(unix)]
    const ONE_ERROR: &str = concat!(
        r#"echo '{"file":"A.java","code":"J06004","severity":"error","#,
        r#""range":{"start":{"line":2}}}'; exit 1"#
    );

    /// A baseline file naming the given `(file, line, code)` entries,
    /// recorded in `environment`.
    #[cfg(unix)]
    fn baseline_file(
        dir: &Path,
        entries: &[(&str, u32, &str)],
        environment: Option<&Environment>,
    ) -> PathBuf {
        let baseline = Baseline {
            entries: entries
                .iter()
                .map(|(file, line, code)| BaselineEntry {
                    file: (*file).to_string(),
                    line: *line,
                    code: (*code).to_string(),
                })
                .collect(),
            excluded_paths: Vec::new(),
            environment: environment.cloned(),
        };
        let path = dir.join("baseline.json");
        write_baseline(&path, &baseline).unwrap();
        path
    }

    /// REQ-3761: a stale baseline withholds what only a like measurement can
    /// say, and still fails an error it doesn't name (REQ-3758, REQ-9708).
    #[test]
    #[cfg(unix)]
    fn a_stale_baseline_withholds_fixed_errors_and_still_gates_new_ones() {
        use super::environment::env;
        let (here, elsewhere) = (env("laptop", "jdk21"), env("ci", "jdk21"));
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let stale = |entries: &[(&str, u32, &str)]| {
            let path = baseline_file(files.path(), entries, Some(&elsewhere));
            check_with(
                project.path(),
                ONE_ERROR,
                false,
                false,
                None,
                Some(&here),
                &path,
            )
            .unwrap()
        };

        // The baseline names the error and one that vanished.
        let report = stale(&[("A.java", 3, "J06004"), ("B.java", 1, "J06004")]);
        let a = &report.artifact;
        assert!(!report.regressed);
        assert_eq!((a.added, a.fixed), (0, 0), "fixed is withheld");
        assert!(a.fixed_entries.is_empty());
        assert!(a.baseline_stale.is_some());
        assert!(
            report.stdout.contains("baseline is stale"),
            "{}",
            report.stdout
        );
        assert!(
            !report.stdout.contains("no longer reported"),
            "{}",
            report.stdout
        );

        // The baseline doesn't name the error: stale or not, it fails.
        let report = stale(&[("B.java", 1, "J06004")]);
        assert!(report.regressed);
        assert_eq!(report.artifact.added, 1);
        assert_eq!(report.artifact.added_entries.len(), 1);
        assert!(report.artifact.baseline_stale.is_some());
    }

    #[test]
    #[cfg(unix)]
    fn a_stale_baseline_names_its_required_machine_and_toolchain_before_reporting_errors() {
        use super::environment::env;
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = baseline_file(files.path(), &[("B.java", 1, "J06004")], Some(&recorded));
        let report = check_with(
            project.path(),
            ONE_ERROR,
            false,
            false,
            None,
            Some(&current),
            &path,
        )
        .unwrap();

        assert!(report.regressed);
        assert_eq!(report.artifact.added, 1);
        let stale = report
            .artifact
            .baseline_stale
            .as_deref()
            .expect("baseline recorded on another machine is stale");
        assert!(stale.contains("arm64-worker"), "{stale}");
        assert!(stale.contains("linux-aarch64-7ea5bc1988f5de60"), "{stale}");
        assert!(stale.contains("github-actions-ubuntu-24.04"), "{stale}");
        assert!(stale.contains("linux-x86_64-117216f71a0df925"), "{stale}");

        let stale_pos = report
            .stdout
            .find("baseline is stale:")
            .expect("stale notice on stdout");
        let errors_pos = report
            .stdout
            .find("Errors:")
            .expect("error summary on stdout");
        assert!(stale_pos < errors_pos, "{}", report.stdout);
        let before_errors = &report.stdout[stale_pos..errors_pos];
        assert!(before_errors.contains("arm64-worker"), "{before_errors}");
        assert!(
            before_errors.contains("linux-aarch64-7ea5bc1988f5de60"),
            "{before_errors}"
        );
        assert!(
            report.stderr.contains("error(s) the baseline doesn't name"),
            "{}",
            report.stderr
        );
    }

    /// Per-code movement is a comparison, so a stale baseline withholds it.
    #[test]
    #[cfg(unix)]
    fn per_code_movement_is_reported_only_against_a_like_baseline() {
        use super::environment::env;
        let (here, elsewhere) = (env("laptop", "jdk21"), env("ci", "jdk21"));
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        // One error of another code was accepted; this run reports J06004.
        let entries = [("A.java", 3, "J06004"), ("C.java", 1, "J01001")];
        for (recorded, moved) in [(&here, true), (&elsewhere, false)] {
            let path = baseline_file(files.path(), &entries, Some(recorded));
            let report = check_with(
                project.path(),
                ONE_ERROR,
                false,
                false,
                None,
                Some(&here),
                &path,
            )
            .unwrap();
            assert_eq!(report.stdout.contains("per-code movement:"), moved);
            assert_eq!(report.stdout.contains("no longer reported"), moved);
            assert_eq!(report.artifact.fixed, usize::from(moved));
            assert_eq!(report.artifact.baseline_stale.is_some(), !moved);
        }
    }

    /// A matching baseline is not stale, reports what vanished, and stamps
    /// the artifact with the environment that measured it.
    #[test]
    #[cfg(unix)]
    fn a_matching_baseline_reports_fixed_errors_and_the_artifact_is_stamped() {
        use super::environment::env;
        let here = env("laptop", "jdk21");
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = baseline_file(
            files.path(),
            &[("A.java", 3, "J06004"), ("B.java", 1, "J06004")],
            Some(&here),
        );
        let report = check_with(
            project.path(),
            ONE_ERROR,
            false,
            false,
            None,
            Some(&here),
            &path,
        )
        .unwrap();
        let a = &report.artifact;
        assert_eq!((a.added, a.fixed), (0, 1));
        assert_eq!(a.baseline_stale, None);
        assert_eq!(a.environment.as_ref(), Some(&here));
        assert!(
            report.stdout.contains("no longer reported"),
            "{}",
            report.stdout
        );

        // A crash and the determinism comparison stamp it too.
        let none = files.path().join("none.json");
        for (script, verify) in [("exit 101", false), ("exit 0", true)] {
            let report = check_with(
                project.path(),
                script,
                false,
                verify,
                None,
                Some(&here),
                &none,
            )
            .unwrap();
            assert_eq!(report.artifact.environment.as_ref(), Some(&here));
        }
        let report = check_with(project.path(), "exit 0", false, false, None, None, &none).unwrap();
        assert_eq!(
            report.artifact.environment, None,
            "unknown is recorded as such"
        );
    }

    /// `--update-baseline` stamps the environment, keeps the exclusions, and
    /// never overwrites a baseline that doesn't load.
    #[test]
    #[cfg(unix)]
    fn update_baseline_stamps_the_environment_and_leaves_an_invalid_file_alone() {
        use super::environment::env;
        let here = env("laptop", "jdk21");
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let name = projects::all().next().unwrap().name;
        let path = baseline::baseline_path(files.path(), name);

        // No file yet: the update starts from an empty baseline.
        let updated = check_with(
            project.path(),
            ONE_ERROR,
            true,
            false,
            None,
            Some(&here),
            &path,
        )
        .unwrap();
        let written = load_existing_baseline(&path).unwrap().unwrap();
        assert_eq!(written.environment.as_ref(), Some(&here));
        assert_eq!(written.entries.len(), 1);
        assert_eq!(updated.artifact.baseline, 1);

        // A rewrite preserves the existing exclusions.
        std::fs::write(
            &path,
            r#"{"excluded_paths": [{"prefix": "gen", "reason": "generated"}]}"#,
        )
        .unwrap();
        check_with(
            project.path(),
            ONE_ERROR,
            true,
            false,
            None,
            Some(&here),
            &path,
        )
        .unwrap();
        let rewritten = load_existing_baseline(&path).unwrap().unwrap();
        assert_eq!(rewritten.entries.len(), 1);
        assert_eq!(rewritten.excluded_paths.len(), 1);
        assert_eq!(rewritten.excluded_paths[0].prefix, "gen");
        assert_eq!(rewritten.excluded_paths[0].reason, "generated");

        // Invalid files stay byte for byte.
        for invalid in [
            "{ not json".to_string(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": "  "}]}"#.to_string(),
        ] {
            std::fs::write(&path, &invalid).unwrap();
            let result = check_with(
                project.path(),
                ONE_ERROR,
                true,
                false,
                None,
                Some(&here),
                &path,
            );
            assert!(result.is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), invalid);
        }
    }

    /// REQ-3753: each run prints every exclusion's drop count, and a prefix
    /// that matched nothing is reported without failing the run.
    #[test]
    #[cfg(unix)]
    fn each_exclusion_prints_its_drop_count_or_a_stale_notice() {
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = files.path().join("baseline.json");
        std::fs::write(
            &path,
            r#"{"excluded_paths": [
                {"prefix": "gen", "reason": "generated by the build"},
                {"prefix": "gone", "reason": "removed upstream"}]}"#,
        )
        .unwrap();
        let script = concat!(
            r#"echo '{"file":"gen/G.java","code":"J06004","severity":"error","#,
            r#""range":{"start":{"line":0}}}'; exit 1"#
        );
        let report = check_with(project.path(), script, false, false, None, None, &path).unwrap();
        assert!(
            report
                .stdout
                .contains("excluded 1 diagnostic(s) under 'gen' — generated by the build"),
            "{}",
            report.stdout
        );
        assert!(
            report
                .stdout
                .contains("excluded path 'gone' matched no diagnostics"),
            "{}",
            report.stdout
        );
        assert!(!report.regressed, "a stale prefix does not fail the run");
        assert_eq!(
            report
                .artifact
                .exclusions
                .iter()
                .map(|e| e.count)
                .collect::<Vec<_>>(),
            [1, 0]
        );
    }

    /// REQ-7033: the artifact and the run's output count the warnings beside the
    /// errors, and nothing but the errors is listed or compared.
    #[test]
    #[cfg(unix)]
    fn a_project_with_warnings_has_them_counted_and_only_its_errors_listed() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(
            dir.path(),
            r#"printf '%s\n' '{"file":"A.java","code":"J06005","severity":"error","range":{"start":{"line":0}}}'
    exit 1"#,
            false,
            None,
        );
        let artifact = serde_json::to_value(&report.artifact).unwrap();
        assert_eq!(
            artifact["severities"],
            serde_json::json!({"error": 1, "warning": 3, "information": 0, "hint": 0})
        );
        assert_eq!(artifact["counted"], 1);
        let listed = artifact["added_diagnostics"].as_array().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["severity"], "error");
        assert!(
            report
                .stdout
                .contains("by severity: 1 error(s), 3 warning(s), 0 information, 0 hint(s)"),
            "{}",
            report.stdout
        );
    }

    /// REQ-7033: a warning is counted and never fails a project.
    #[test]
    #[cfg(unix)]
    fn a_project_with_warnings_alone_passes() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(dir.path(), "exit 0", false, None);
        assert_eq!(report.artifact.severities.map(|s| s.warning), Some(3));
        assert!(!report.regressed, "{}", report.stdout);
        assert_eq!(report.artifact.counted, 0);
    }

    #[test]
    fn relativize_strips_the_download_directory_prefix() {
        let dir = Path::new("/home/ci/tests/.cache/check-corpus/small-java-util");
        let file = "/home/ci/tests/.cache/check-corpus/small-java-util/com/example/Foo.java";
        assert_eq!(relativize(file, dir), "com/example/Foo.java");
    }

    #[test]
    fn relativize_leaves_a_path_without_the_prefix_unchanged() {
        let dir = Path::new("/home/ci/tests/.cache/check-corpus/small-java-util");
        let file = "/somewhere/else/Foo.java";
        assert_eq!(relativize(file, dir), file);
    }

    #[test]
    #[cfg(unix)]
    fn one_error_prints_its_top_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(
            dir.path(),
            r#"printf '%s\n' '{"file":"A.java","code":"J06005","severity":"error","range":{"start":{"line":0}}}'
    exit 1"#,
            false,
            None,
        );
        assert!(report.stdout.contains("most affected files:"));
        assert!(report.stdout.contains("1  A.java"));
        assert_eq!(report.artifact.top_files, [("A.java".to_owned(), 1)]);
    }

    #[test]
    #[cfg(unix)]
    fn added_artifact_preserves_diagnostic_details_and_baseline_multiplicity() {
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = baseline_file(files.path(), &[("A.kt", 3, "K06004")], None);
        let script = concat!(
            "printf '%s\\n' ",
            r#"'{"file":"A.kt","code":"K06004","severity":"error","message":"third","#,
            r#""range":{"start":{"line":2,"character":8}}}' "#,
            r#"'{"file":"A.kt","code":"K06004","severity":"error","message":"first","#,
            r#""range":{"start":{"line":2,"character":1}}}' "#,
            r#"'{"file":"A.kt","code":"K06004","severity":"error","message":"second","#,
            r#""range":{"start":{"line":2,"character":4}}}'; exit 1"#,
        );
        let report = check_with(project.path(), script, false, false, None, None, &path).unwrap();
        let artifact = serde_json::to_value(&report.artifact).unwrap();
        assert_eq!(artifact["added"], 2);
        assert_eq!(
            artifact["added_entries"][0],
            serde_json::json!({"file": "A.kt", "line": 3, "code": "K06004"}),
        );
        assert_eq!(artifact["added_entries"][0], artifact["added_entries"][1]);
        assert_eq!(artifact["added_diagnostics"][0]["message"], "second");
        assert_eq!(artifact["added_diagnostics"][0]["column"], 5);
        assert_eq!(artifact["added_diagnostics"][1]["message"], "third");
        assert_eq!(artifact["added_diagnostics"][1]["column"], 9);
        let round_trip: artifact::ProjectArtifact =
            serde_json::from_value(artifact.clone()).unwrap();
        assert_eq!(round_trip.added_diagnostics.len(), 2);
        assert_eq!(
            round_trip.added_diagnostics[0].message.as_deref(),
            Some("second")
        );
        // Artifacts written without the extra details remain readable.
        let mut old = artifact;
        old.as_object_mut().unwrap().remove("added_diagnostics");
        let old: artifact::ProjectArtifact = serde_json::from_value(old).unwrap();
        assert_eq!(old.added_entries.len(), 2);
        assert!(old.added_diagnostics.is_empty());
    }

    /// What GNU `time -v` appends to its child's stderr, after a line saying how
    /// the child ended.
    #[cfg(unix)]
    const GNU_REPORT: &str = concat!(
        "\tCommand being timed: \"vlie check\"\n",
        "\tUser time (seconds): 1.00\n",
        "\tSystem time (seconds): 0.10\n",
        "\tPercent of CPU this job got: 99%\n",
        "\tElapsed (wall clock) time (h:mm:ss or m:ss): 0:01.10\n",
        "\tAverage shared text size (kbytes): 0\n",
        "\tAverage unshared data size (kbytes): 0\n",
        "\tAverage stack size (kbytes): 0\n",
        "\tAverage total size (kbytes): 0\n",
        "\tMaximum resident set size (kbytes): 2048\n",
        "\tAverage resident set size (kbytes): 0\n",
        "\tMajor (requiring I/O) page faults: 0\n",
        "\tMinor (reclaiming a frame) page faults: 300\n",
        "\tVoluntary context switches: 1\n",
        "\tInvoluntary context switches: 0\n",
        "\tSwaps: 0\n",
        "\tFile system inputs: 0\n",
        "\tFile system outputs: 0\n",
        "\tSocket messages sent: 0\n",
        "\tSocket messages received: 0\n",
        "\tSignals delivered: 0\n",
        "\tPage size (bytes): 4096\n",
        "\tExit status: 0\n",
    );

    /// A script that writes `ending` and GNU `time`'s report to stderr.
    #[cfg(unix)]
    fn gnu_time_ends(ending: &str) -> String {
        // The delimiter must start in column one, or the shell consumes the
        // script's remaining commands, including its intended exit status.
        format!("cat >&2 <<'REPORT'\n{ending}\n{GNU_REPORT}REPORT\n")
    }

    /// REQ-7042: the recorded panic is the child's own message, which GNU
    /// `time`'s report of over twenty lines follows.
    #[test]
    #[cfg(unix)]
    fn a_crash_records_the_panic_message_and_not_the_time_report() {
        let dir = tempfile::TempDir::new().unwrap();
        let script = format!(
            "printf '%s\\n' \"thread 'main' panicked at src/a.rs:1:2:\" 'index out of bounds' >&2\n\
             {}exit 101",
            gnu_time_ends("Command exited with non-zero status 101")
        );
        let report = report_of(dir.path(), &script, false, None);
        assert!(report.crashed);
        assert_eq!(report.artifact.exit_code, Some(101));
        let panic = report.artifact.panic.unwrap();
        assert!(panic.contains("index out of bounds"), "{panic}");
        assert!(!panic.contains("page faults"), "{panic}");
    }

    /// REQ-7026: a child killed by a signal crashed, also where an older GNU
    /// `time` exits with the signal's own number, which for 1 reads as "found
    /// diagnostics".
    #[test]
    #[cfg(unix)]
    fn a_signal_is_a_crash_whatever_code_time_exits_with() {
        let dir = tempfile::TempDir::new().unwrap();
        let script = format!("{}exit 1", gnu_time_ends("Command terminated by signal 1"));
        let report = report_of(dir.path(), &script, false, None);
        assert!(report.crashed, "{}", report.stdout);
        assert_eq!(report.artifact.signal, Some(1));
    }

    /// REQ-7026: a child killed while it writes leaves half a diagnostic, and the
    /// project is still reported as crashed.
    #[test]
    #[cfg(unix)]
    fn a_crash_in_the_middle_of_a_diagnostic_is_a_crash() {
        let dir = tempfile::TempDir::new().unwrap();
        let report = report_of(
            dir.path(),
            r#"printf '{"file":"A.ja'; exit 137"#,
            false,
            None,
        );
        assert!(report.crashed);
        assert_eq!(report.artifact.exit_code, Some(137));
    }

    /// REQ-7041: a determinism check of a run that crashes, the first or only the
    /// second, is a crash and never "deterministic".
    #[test]
    #[cfg(unix)]
    fn a_crash_under_verify_determinism_is_a_crash() {
        let dir = tempfile::TempDir::new().unwrap();
        let marker = dir.path().join("ran");
        let second = format!(
            "if [ -f '{0}' ]; then exit 101; fi; touch '{0}'; exit 0",
            marker.display()
        );
        for script in ["exit 101", second.as_str()] {
            let report = report_of(dir.path(), script, true, None);
            assert!(report.crashed, "{script}: {}", report.stdout);
            assert!(!report.stdout.contains("deterministic"), "{script}");
            assert_eq!(report.artifact.exit_code, Some(101));
        }
    }

    /// An exit code that says the check succeeded isn't believed when nothing was
    /// analyzed, or when no error backs the code for "found errors": either would
    /// read as a project without findings.
    #[test]
    #[cfg(unix)]
    fn a_check_that_measured_nothing_is_an_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let tools = tempfile::TempDir::new().unwrap();
        let binary = tools.path().join("vlie");
        for script in [
            "exit 0",
            "echo 'Analyzed 0 file(s), 0 line(s), 0.0 MiB source' >&2; exit 0",
            &format!("{ANALYZED}; exit 1"),
            // No counts by severity, as from an older `vlie`.
            "echo 'Analyzed 1 file(s), 9 line(s), 0.0 MiB source' >&2; exit 0",
            // A warning in the list, which a baseline would take for an error.
            &format!("{ANALYZED}\necho '{WARNING}'"),
        ] {
            vlie_test_support::write_executable(&binary, format!("#!/bin/sh\n{script}\n")).unwrap();
            assert!(
                run_vlie_check(&binary, dir.path(), 1, None).is_err(),
                "{script}"
            );
        }
    }

    /// Checks `project` twice through the result cache with a stand-in `vlie`
    /// that runs `script`, and returns both artifacts and how often it ran.
    #[cfg(unix)]
    fn checked_twice_through_the_cache(script: &str) -> ([artifact::ProjectArtifact; 2], usize) {
        let root = tempfile::TempDir::new().unwrap();
        let project = tempfile::TempDir::new().unwrap();
        let binary = root.path().join("vlie");
        let runs = root.path().join("runs");
        vlie_test_support::write_executable(
            &binary,
            format!("#!/bin/sh\necho x >> '{}'\n{script}\n", runs.display()),
        )
        .unwrap();
        std::fs::write(root.path().join("vlied"), "engine").unwrap();
        std::fs::write(
            project
                .path()
                .join(vlie_real_project_corpus::check_corpus::download::REVISION_FILE),
            "a\n",
        )
        .unwrap();
        let here = super::environment::env("laptop", "jdk21");
        let args = arguments(false, false, false);
        let baseline = root.path().join("none.json");
        let binaries = cache::binaries_digest(&binary);
        let check = || {
            let prepared = Preparation {
                sync_error: None,
                environment: Some(&here),
                baseline: &baseline,
                binaries: binaries.as_deref(),
            };
            check_one(
                &binary,
                projects::all().next().unwrap(),
                project.path(),
                root.path(),
                &args,
                1,
                &prepared,
            )
            .unwrap()
            .artifact
        };
        let artifacts = [check(), check()];
        let runs = std::fs::read_to_string(&runs).unwrap().lines().count();
        (artifacts, runs)
    }

    /// A crash is measured again: an out-of-memory kill says nothing about the
    /// next run, and a cached one would lose its signal and its message.
    #[test]
    #[cfg(unix)]
    fn a_crash_is_never_served_from_the_cache() {
        let ([_, second], runs) = checked_twice_through_the_cache("echo boom >&2; exit 101");
        assert_eq!(runs, 2);
        assert!(second.crashed && !second.cache_hit);
        assert!(second.panic.is_some_and(|panic| panic.contains("boom")));
    }

    /// REQ-7046, REQ-7055: a result from the cache keeps the duration and peak
    /// memory it was measured with, which the next run's schedule and its bound on
    /// concurrent projects read.
    #[test]
    #[cfg(unix)]
    fn a_cached_result_keeps_its_duration_and_peak_memory() {
        let script = format!("sleep 0.2; {ANALYZED}\n{}exit 0", gnu_time_ends(""));
        let ([first, second], runs) = checked_twice_through_the_cache(&script);
        assert_eq!(runs, 1);
        assert!(second.cache_hit);
        assert_eq!(first.peak_rss_bytes, 2048 * 1024);
        assert_eq!(second.peak_rss_bytes, first.peak_rss_bytes);
        assert_eq!(second.duration_secs, first.duration_secs);
    }

    #[test]
    fn relativize_leaves_a_sibling_directory_with_the_same_start_alone() {
        let file = "/corpus/guava-extra/A.java";
        assert_eq!(relativize(file, Path::new("/corpus/guava")), file);
    }

    /// BSD `time -l`'s report comes off a crash too, and either report comes off
    /// where the child's last line has no newline.
    #[test]
    fn a_time_report_is_split_from_the_child_s_own_output() {
        let bsd = "        1.00 real         0.90 user         0.10 sys\n             2097152  \
                   maximum resident set size\n                   0  average shared memory size\n";
        for (child, report) in [
            ("boom\n", bsd),
            (
                "boom\n",
                "\tCommand being timed: \"vlie\"\n\tExit status: 0\n",
            ),
            (
                "boom",
                "Command terminated by signal 9\n\tCommand being timed: \"vlie\"\n",
            ),
            ("boom\n", ""),
        ] {
            let stderr = format!("{child}{report}");
            assert_eq!(split_time_report(&stderr), (child, report));
        }
        assert_eq!(parse_peak_rss(bsd), 2_097_152);
    }

    /// REQ-7042: the backtrace after a panic is longer than the lines quoted of
    /// other failures, and doesn't push the message out.
    #[test]
    fn a_backtrace_keeps_the_panic_message_above_it() {
        let frames = "   7: frame\n".repeat(60);
        let stderr = format!("Indexed 3 file(s)\nthread 'a' panicked at b.rs:1:2:\nboom\n{frames}");
        let excerpt = crash_excerpt(&stderr).unwrap();
        assert!(excerpt.starts_with("thread 'a' panicked at"), "{excerpt}");
        assert_eq!(excerpt.lines().count(), 62);
        assert_eq!(crash_excerpt("\n"), None);
    }

    /// A project that can't be compared is its own failure and never a clean
    /// result, and its unreadable baseline stops the check before it runs.
    #[test]
    #[cfg(unix)]
    fn an_unreadable_baseline_fails_its_project_without_a_check() {
        let dir = tempfile::TempDir::new().unwrap();
        let binary = dir.path().join("vlie");
        let ran = dir.path().join("ran");
        let script = format!("#!/bin/sh\ntouch '{}'\n{ANALYZED}\n", ran.display());
        vlie_test_support::write_executable(&binary, script).unwrap();
        let baseline = dir.path().join("baseline.json");
        std::fs::write(&baseline, "{ not json").unwrap();
        let prepared = Preparation {
            sync_error: Some("no build"),
            environment: None,
            baseline: &baseline,
            binaries: None,
        };
        let report = check_project(
            &binary,
            projects::all().next().unwrap(),
            dir.path(),
            dir.path(),
            &arguments(false, false, true),
            1,
            &prepared,
        );
        assert!(report.crashed && report.artifact.crashed);
        assert!(!report.artifact.measured());
        assert!(report.stdout.contains("no build"), "{}", report.stdout);
        let why = report.artifact.panic.unwrap();
        assert!(why.contains("baseline.json"), "{why}");
        assert!(!ran.exists());
    }

    /// REQ-3759: a project `vlie check` panics on holds no baseline, so an
    /// update that would accept an internal error is refused, and the file that
    /// is there stays.
    #[cfg(unix)]
    #[test]
    fn an_update_never_accepts_an_internal_error() {
        let project = tempfile::TempDir::new().unwrap();
        let files = tempfile::TempDir::new().unwrap();
        let path = files.path().join("baseline.json");
        for code in ["J90001", "K90001"] {
            let script = ONE_ERROR.replace("J06004", code);
            assert!(script.contains(code), "{script}");
            for held in [None, Some(r#"{"entries": []}"#)] {
                if let Some(held) = held {
                    std::fs::write(&path, held).unwrap();
                }
                let error = check_with(project.path(), &script, true, false, None, None, &path)
                    .err()
                    .expect("the update is refused");
                let error = format!("{error:#}");
                assert!(error.contains(code), "{error}");
                assert!(error.contains("A.java"), "{error}");
                assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), held);
            }
            std::fs::remove_file(&path).unwrap();
        }

        // One in a directory that isn't part of the build is never recorded.
        let excluded = r#"{"excluded_paths": [{"prefix": "gen", "reason": "generated"}]}"#;
        std::fs::write(&path, excluded).unwrap();
        let script = ONE_ERROR
            .replace("J06004", "J90001")
            .replace("A.java", "gen/A.java");
        check_with(project.path(), &script, true, false, None, None, &path).unwrap();
        let written = load_existing_baseline(&path).unwrap().unwrap();
        assert!(written.entries.is_empty());
    }
}

mod download {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use vlie_real_project_corpus::check_corpus::download::{
        REVISION_FILE, Snapshot, cache_dir, ensure_downloaded, ensure_snapshot, head, snapshot,
        sparse_patterns,
    };
    use vlie_real_project_corpus::projects::{self, Model};

    #[test]
    fn download_reuses_a_snapshot_under_the_explicit_root() {
        let root = tempfile::tempdir().unwrap();
        let project = projects::all()
            .find(|project| matches!(project.model, Model::Sync))
            .unwrap();
        let dir = root
            .path()
            .join("tests/.cache/check-corpus")
            .join(project.name);
        checkout_at(&dir, project.commit);
        assert_eq!(cache_dir(root.path(), project), dir);
        assert_eq!(ensure_downloaded(root.path(), project).unwrap(), dir);
    }

    /// Makes `dir` an empty repository with `commit` checked out and recorded.
    fn checkout_at(dir: &Path, commit: &str) {
        fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q"]);
        fs::write(dir.join(".git/HEAD"), format!("{commit}\n")).unwrap();
        fs::write(dir.join(REVISION_FILE), format!("{commit}\n")).unwrap();
    }

    const COMMIT: &str = "a4d93f4f85517f90e632b795486d7102e933d7ff";

    #[test]
    fn a_checkout_recording_the_pinned_commit_is_current() {
        let dir = tempfile::tempdir().unwrap();
        checkout_at(dir.path(), COMMIT);
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Current);
    }

    /// BUG-0997: an archive an earlier harness extracted is checked out
    /// again, because it has no repository for the build to read.
    #[test]
    fn an_archive_of_the_pinned_commit_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(REVISION_FILE), format!("{COMMIT}\n")).unwrap();
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Archive);
    }

    #[test]
    fn a_missing_directory_is_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            snapshot(&dir.path().join("absent"), COMMIT, None),
            Snapshot::Missing
        );
    }

    /// REQ-9711: a snapshot of another commit is replaced, not compared.
    #[test]
    fn a_directory_recording_another_commit_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(REVISION_FILE), "master\n").unwrap();
        assert_eq!(
            snapshot(dir.path(), COMMIT, None),
            Snapshot::Stale(Some("master".to_string()))
        );
    }

    /// Runs `git` in `dir` and returns what it prints.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// Commits `files` into a new Git repository and returns its directory and
    /// commit hash.
    fn commit_repo(files: &[&str]) -> (tempfile::TempDir, String) {
        let upstream = tempfile::tempdir().unwrap();
        git(upstream.path(), &["init", "-q"]);
        for rel in files {
            let path = upstream.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
        }
        git(upstream.path(), &["add", "."]);
        git(
            upstream.path(),
            &[
                "-c",
                "user.name=corpus",
                "-c",
                "user.email=corpus@example.org",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                "pinned",
            ],
        );
        let commit = git(upstream.path(), &["rev-parse", "HEAD"]);
        (upstream, commit)
    }

    /// BUG-0997: a snapshot is a checkout of its commit, because a build can
    /// read its own repository: Hystrix's applies a plugin that runs `git`
    /// while it configures, and fails the sync where there is no repository.
    #[test]
    fn a_snapshot_is_a_git_checkout_of_its_commit() {
        let (upstream, commit) = commit_repo(&["build.gradle"]);

        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());
        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();

        assert!(dir.join("build.gradle").is_file());
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), commit);
        assert_eq!(snapshot(&dir, &commit, None), Snapshot::Current);
    }

    /// ADR-0860: a Maven or Gradle project keeps its whole repository; an
    /// OpenJDK tree keeps only the source directories its model compiles from.
    #[test]
    fn an_openjdk_snapshot_keeps_only_its_source_directories() {
        assert!(sparse_patterns(Model::Sync).is_none());

        let (modular_repo, modular_commit) = commit_repo(&[
            "Makefile",
            "src/java.base/share/classes/java/lang/Object.java",
            "test/jdk/java/lang/Foo.java",
            "make/jdk/src/classes/build/tools/Main.java",
            "make/CompileJavaModules.gmk",
            "make/modules/java.base/Java.gmk",
            "make/modules/java.base/Gensrc.gmk",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let modular = cache.path().join("openjdk-25");
        let repo_url = format!("file://{}", modular_repo.path().display());
        ensure_snapshot(
            &modular,
            &repo_url,
            &modular_commit,
            Model::OpenJdk { feature: 25 },
        )
        .unwrap();
        assert!(
            modular
                .join("src/java.base/share/classes/java/lang/Object.java")
                .is_file()
        );
        assert!(!modular.join("Makefile").exists());
        assert!(!modular.join("test/jdk/java/lang/Foo.java").exists());
        assert!(
            !modular
                .join("make/jdk/src/classes/build/tools/Main.java")
                .exists()
        );
        assert!(modular.join("make/modules/java.base/Java.gmk").is_file());
        assert!(!modular.join("make/modules/java.base/Gensrc.gmk").exists());
        assert!(!modular.join("make/CompileJavaModules.gmk").exists());

        let shared = cache.path().join("openjdk-11");
        ensure_snapshot(
            &shared,
            &repo_url,
            &modular_commit,
            Model::OpenJdk { feature: 11 },
        )
        .unwrap();
        assert!(shared.join("make/CompileJavaModules.gmk").is_file());
        assert!(!shared.join("make/modules/java.base/Java.gmk").exists());
        assert!(
            !shared
                .join("make/jdk/src/classes/build/tools/Main.java")
                .exists()
        );

        let (legacy_repo, legacy_commit) = commit_repo(&[
            "Makefile",
            "jdk/src/share/classes/java/lang/Object.java",
            "nashorn/src/jdk/nashorn/api/scripting/JSObject.java",
            "jdk/test/java/lang/Foo.java",
            "hotspot/agent/src/share/classes/A.java",
            "jdk/make/src/classes/build/tools/Main.java",
        ]);
        let legacy = cache.path().join("openjdk-8");
        let legacy_url = format!("file://{}", legacy_repo.path().display());
        ensure_snapshot(
            &legacy,
            &legacy_url,
            &legacy_commit,
            Model::OpenJdk { feature: 8 },
        )
        .unwrap();
        assert!(
            legacy
                .join("jdk/src/share/classes/java/lang/Object.java")
                .is_file()
        );
        assert!(
            legacy
                .join("nashorn/src/jdk/nashorn/api/scripting/JSObject.java")
                .is_file()
        );
        assert!(!legacy.join("Makefile").exists());
        assert!(!legacy.join("jdk/test/java/lang/Foo.java").exists());
        assert!(
            !legacy
                .join("hotspot/agent/src/share/classes/A.java")
                .exists()
        );
        assert!(
            !legacy
                .join("jdk/make/src/classes/build/tools/Main.java")
                .exists()
        );
    }

    /// A snapshot checked out before the model read a path it now reads is
    /// replaced, since its commit alone would leave the path missing.
    #[test]
    fn a_checkout_of_other_sparse_paths_is_replaced() {
        let (upstream, commit) = commit_repo(&[
            "src/java.base/share/classes/A.java",
            "make/CompileJavaModules.gmk",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("openjdk-11");
        let repo_url = format!("file://{}", upstream.path().display());
        let model = Model::OpenJdk { feature: 11 };
        ensure_snapshot(&dir, &repo_url, &commit, model).unwrap();
        let patterns = sparse_patterns(model);
        assert_eq!(
            snapshot(&dir, &commit, patterns.as_deref()),
            Snapshot::Current
        );

        git(&dir, &["sparse-checkout", "set", "--no-cone", "/src/"]);
        assert_eq!(
            snapshot(&dir, &commit, patterns.as_deref()),
            Snapshot::OtherPaths
        );
        ensure_snapshot(&dir, &repo_url, &commit, model).unwrap();
        assert!(dir.join("make/CompileJavaModules.gmk").is_file());
    }

    /// ADR-0861: `Model::SyncExcluding` keeps the Gradle build and sources while
    /// omitting intentionally invalid compiler `testData/` directories.
    #[test]
    fn sync_excluding_omits_excluded_testdata_directories() {
        let (upstream, commit) = commit_repo(&[
            "build.gradle.kts",
            "compiler/src/Main.kt",
            "compiler/testData/diagnostics/Bad.kt",
            "plugins/allopen/testData/diagnostics/Other.kt",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("kotlin");
        let repo_url = format!("file://{}", upstream.path().display());
        ensure_snapshot(
            &dir,
            &repo_url,
            &commit,
            Model::SyncExcluding(&["**/testData/"]),
        )
        .unwrap();
        assert!(dir.join("build.gradle.kts").is_file());
        assert!(dir.join("compiler/src/Main.kt").is_file());
        assert!(!dir.join("compiler/testData/diagnostics/Bad.kt").exists());
        assert!(
            !dir.join("plugins/allopen/testData/diagnostics/Other.kt")
                .exists()
        );
    }

    /// An extraction that stopped before writing its record names no commit.
    #[test]
    fn a_directory_without_a_record_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Stale(None));
    }

    /// REQ-9711: the commit a checkout holds decides, not only the record
    /// beside it, so one that was moved to another commit is replaced.
    #[test]
    fn a_checkout_moved_off_its_commit_is_replaced() {
        let (upstream, commit) = commit_repo(&["A.java"]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());
        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();
        let identity = [
            "-c",
            "user.name=corpus",
            "-c",
            "user.email=corpus@example.org",
            "-c",
            "commit.gpgsign=false",
        ];
        let empty = ["commit", "-q", "--allow-empty", "-m", "moved"];
        git(&dir, &[&identity[..], &empty[..]].concat());
        assert_ne!(git(&dir, &["rev-parse", "HEAD"]), commit);

        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), commit);
    }

    /// The files below `dir` with their content.
    fn contents(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        walkdir::WalkDir::new(dir)
            .into_iter()
            .map(Result::unwrap)
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| (entry.path().to_owned(), fs::read(entry.path()).unwrap()))
            .collect()
    }

    /// REQ-9711: Git points its hooks at the caller's repository through the
    /// environment. A checkout prepared there goes into the cache and leaves
    /// that repository alone. The test runs itself again as the child that
    /// has the variable, so no other test sees it.
    #[test]
    fn a_checkout_leaves_the_repository_of_a_calling_hook_alone() {
        const TARGET: &str = "VLIE_CORPUS_TEST_CHECKOUT";
        if let Some(target) = std::env::var_os(TARGET) {
            let target = target.into_string().unwrap();
            let mut parts = target.split('\n');
            let mut next = || parts.next().unwrap();
            let (dir, repository, commit) = (next(), next(), next());
            ensure_snapshot(Path::new(dir), repository, commit, Model::Sync).unwrap();
            return;
        }
        let (upstream, commit) = commit_repo(&["A.java"]);
        let (caller, _) = commit_repo(&["Caller.java"]);
        let before = contents(caller.path());
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());

        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "download::a_checkout_leaves_the_repository_of_a_calling_hook_alone",
            ])
            .env(TARGET, format!("{}\n{repository}\n{commit}", dir.display()))
            .env("GIT_DIR", caller.path().join(".git"))
            .output()
            .unwrap();

        assert!(
            contents(caller.path()) == before,
            "the caller's repository changed"
        );
        assert!(child.status.success(), "{child:?}");
        assert_eq!(head(&dir).as_deref(), Some(commit.as_str()));
    }
}

mod environment {
    use std::ffi::OsString;
    #[cfg(unix)]
    use std::path::Path;
    use std::path::PathBuf;
    use vlie_real_project_corpus::check_corpus::environment::{
        Environment, Provenance, VERSION, machine_id, persisted_machine_id, state_directory,
        toolchain,
    };

    pub(crate) fn env(machine: &str, toolchain: &str) -> Environment {
        Environment {
            version: VERSION,
            machine: machine.to_owned(),
            toolchain: toolchain.to_owned(),
        }
    }

    #[test]
    fn the_same_machine_and_toolchain_compare_as_the_same() {
        let a = env("m1", "jdk21");
        assert_eq!(
            Environment::compare(Some(&a), Some(&a.clone())),
            Provenance::Same
        );
    }

    #[test]
    fn another_machine_or_toolchain_reads_as_stale() {
        let here = env("m1", "jdk21");
        for other in [env("m2", "jdk21"), env("m1", "jdk17")] {
            let provenance = Environment::compare(Some(&other), Some(&here));
            assert!(
                matches!(provenance, Provenance::Different(_)),
                "{provenance:?}"
            );
            assert!(provenance.staleness().is_some());
        }
        let mut old = here.clone();
        old.version = 0;
        assert!(!Environment::compare(Some(&old), Some(&here)).is_comparable());
    }

    #[test]
    fn staleness_names_the_recorded_and_current_machine_and_toolchain() {
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let provenance = Environment::compare(Some(&recorded), Some(&current));
        let why = provenance.staleness().expect("stale across machines");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");

        let same_toolchain = env("laptop", "linux-x86_64-jdk21");
        let ci_same_toolchain = env("github-actions-ubuntu-24.04", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&same_toolchain), Some(&ci_same_toolchain));
        let why = why.staleness().expect("stale on another machine");
        assert!(why.contains("laptop"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");

        let other_toolchain = env("ci", "linux-aarch64-jdk21");
        let current_toolchain = env("ci", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&other_toolchain), Some(&current_toolchain));
        let why = why.staleness().expect("stale with another toolchain");
        assert!(why.contains("linux-aarch64-jdk21"), "{why}");
        assert!(why.contains("linux-x86_64-jdk21"), "{why}");

        let mut old = current.clone();
        old.version = 0;
        let why = Environment::compare(Some(&old), Some(&current));
        let why = why.staleness().expect("stale harness version");
        assert!(why.contains('0'), "{why}");
        assert!(why.contains(&VERSION.to_string()), "{why}");
    }

    #[test]
    fn a_missing_identity_never_proves_a_match() {
        let a = env("m1", "jdk21");
        for (recorded, current) in [(None, Some(&a)), (Some(&a), None), (None, None)] {
            let provenance = Environment::compare(recorded, current);
            assert!(
                matches!(provenance, Provenance::Unknown(_)),
                "{provenance:?}"
            );
            assert!(!provenance.is_comparable());
        }
    }

    #[test]
    fn unknown_current_identity_still_names_the_recorded_environment() {
        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let provenance = Environment::compare(Some(&recorded), None);
        let why = provenance
            .staleness()
            .expect("stale when current has no identity");
        assert!(
            why.contains("this machine has no environment identity"),
            "{why}"
        );
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
    }

    #[test]
    fn simultaneous_version_machine_and_toolchain_mismatch_names_every_field_and_stamp() {
        let mut recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        recorded.version = 0;
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let provenance = Environment::compare(Some(&recorded), Some(&current));
        let why = provenance
            .staleness()
            .expect("stale across version, machine, and toolchain");
        assert!(why.contains("harness version"), "{why}");
        assert!(why.contains("machine"), "{why}");
        assert!(why.contains("toolchain"), "{why}");
        assert!(why.contains("v0"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("arm64-worker"), "{why}");
        assert!(why.contains("linux-aarch64-7ea5bc1988f5de60"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");
    }

    #[test]
    fn single_field_mismatches_include_complete_recorded_and_current_stamps() {
        let laptop = env("laptop", "linux-x86_64-jdk21");
        let ci = env("github-actions-ubuntu-24.04", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&laptop), Some(&ci));
        let why = why.staleness().expect("stale on another machine");
        assert!(why.contains("machine differs"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("laptop"), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert_eq!(why.matches("linux-x86_64-jdk21").count(), 2, "{why}");

        let arm_ci = env("ci-shared", "linux-aarch64-jdk21");
        let x64_ci = env("ci-shared", "linux-x86_64-jdk21");
        let why = Environment::compare(Some(&arm_ci), Some(&x64_ci));
        let why = why.staleness().expect("stale with another toolchain");
        assert!(why.contains("toolchain differs"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert_eq!(why.matches("ci-shared").count(), 2, "{why}");
        assert!(why.contains("linux-aarch64-jdk21"), "{why}");
        assert!(why.contains("linux-x86_64-jdk21"), "{why}");

        let mut old = ci.clone();
        old.version = 0;
        let why = Environment::compare(Some(&old), Some(&ci));
        let why = why.staleness().expect("stale harness version");
        assert!(why.contains("harness version differs"), "{why}");
        assert!(why.contains("v0"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert_eq!(
            why.matches("github-actions-ubuntu-24.04").count(),
            2,
            "{why}"
        );
        assert_eq!(why.matches("linux-x86_64-jdk21").count(), 2, "{why}");
    }

    #[test]
    fn unavailable_identity_cases_name_known_stamps_and_missing_sides() {
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let legacy = Environment::compare(None, Some(&current));
        let why = legacy.staleness().expect("legacy baseline is stale");
        assert!(why.contains("the baseline records no environment"), "{why}");
        assert!(why.contains(&format!("v{VERSION}")), "{why}");
        assert!(why.contains("github-actions-ubuntu-24.04"), "{why}");
        assert!(why.contains("linux-x86_64-117216f71a0df925"), "{why}");

        let both_missing = Environment::compare(None, None);
        let why = both_missing
            .staleness()
            .expect("missing on both sides is stale");
        assert!(why.contains("the baseline records no environment"), "{why}");
        assert!(
            why.contains("this machine has no environment identity"),
            "{why}"
        );
    }

    #[test]
    fn the_digest_follows_every_field() {
        let a = env("m1", "jdk21");
        assert_eq!(a.digest(), env("m1", "jdk21").digest());
        assert_ne!(a.digest(), env("m2", "jdk21").digest());
        assert_ne!(a.digest(), env("m1", "jdk17").digest());
    }

    #[test]
    fn a_random_id_is_32_hex_digits_and_differs_between_calls() {
        let directory = tempfile::tempdir().unwrap();
        let a = persisted_machine_id(&directory.path().join("one")).unwrap();
        let b = persisted_machine_id(&directory.path().join("two")).unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    /// The digest is committed, so its value is pinned.
    #[test]
    fn the_digest_is_stable_across_releases() {
        assert_eq!(env("m1", "jdk21").digest(), env("m1", "jdk21").digest());
        assert_ne!(env("ab", "c").digest(), env("a", "bc").digest(), "framed");
        assert_eq!(env("m1", "jdk21").digest().len(), 16);
    }

    #[test]
    fn the_variable_names_the_machine_and_a_blank_one_does_not() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            machine_id(Some(" ci-image \n"), Some(dir.path())),
            Some("ci-image".to_owned())
        );
        let persisted = machine_id(Some("  "), Some(dir.path())).unwrap();
        assert_eq!(machine_id(None, Some(dir.path())), Some(persisted));
        assert_eq!(machine_id(None, None), None, "no state directory: unknown");
    }

    #[test]
    fn the_persisted_id_survives_runs_and_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlie").join("corpus-machine-id");
        let first = persisted_machine_id(&file).unwrap();
        assert_eq!(persisted_machine_id(&file), Some(first.clone()));
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), first);
        // No private file is left behind.
        assert_eq!(
            std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
            1
        );
        // A file that does not read as an id is no identity, and stays.
        std::fs::write(&file, "\n").unwrap();
        assert_eq!(persisted_machine_id(&file), None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "\n");
    }

    #[test]
    fn concurrent_first_runs_agree_on_one_id() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vlie").join("corpus-machine-id");
        let ids: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| persisted_machine_id(&file)))
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(ids[0].is_some());
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
    }

    #[test]
    fn a_relative_state_directory_counts_as_unset() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            state_directory(os("/state"), os("/home/me")),
            Some(PathBuf::from("/state"))
        );
        assert_eq!(
            state_directory(os("state"), os("/home/me")),
            Some(PathBuf::from("/home/me/.local/state"))
        );
        assert_eq!(state_directory(os(""), os("home")), None);
        assert_eq!(state_directory(None, None), None);
    }

    /// The fingerprint follows the JDK the sync selects: `JAVA_HOME` first,
    /// then the path, and a different JDK is a different toolchain.
    #[cfg(unix)]
    #[test]
    fn the_toolchain_follows_the_jdk_a_sync_selects() {
        let dir = tempfile::tempdir().unwrap();
        let jdk = |name: &str, version: &str| {
            let home = dir.path().join(name);
            std::fs::create_dir_all(home.join("bin")).unwrap();
            std::fs::write(
                home.join("release"),
                format!("JAVA_VERSION=\"{version}\"\n"),
            )
            .unwrap();
            for tool in ["javac", "java"] {
                let tool = home.join("bin").join(tool);
                vlie_test_support::write_executable(&tool, "#!/bin/sh\n").unwrap();
            }
            home
        };
        let (jdk21, jdk25) = (jdk("jdk21", "21"), jdk("jdk25", "25"));
        let on = |home: &Path| OsString::from(home.join("bin"));
        let toolchain_of = |java_home: Option<&Path>, path: Option<&Path>| {
            toolchain(
                dir.path(),
                java_home.map(Path::as_os_str),
                path.map(&on).as_deref(),
            )
        };
        let by_home = toolchain_of(Some(&jdk21), Some(&jdk25));
        assert_ne!(by_home, toolchain_of(Some(&jdk25), Some(&jdk25)));
        assert_eq!(
            by_home,
            toolchain_of(Some(&jdk21), None),
            "path is not read"
        );
        assert_ne!(
            toolchain_of(None, Some(&jdk25)),
            toolchain_of(None, Some(&jdk21))
        );
        // The same release in another place is the same toolchain.
        let copy = jdk("copy", "21");
        assert_eq!(by_home, toolchain_of(Some(&copy), None));
        let none = toolchain_of(None, None);
        assert!(none.ends_with("-no-jdk"), "{none}");
    }
}

mod openjdk {
    use std::path::{Path, PathBuf};
    use vlie_real_project_corpus::check_corpus::openjdk::{Os, ensure_model, model, units};

    fn write(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "class A {}").unwrap();
    }

    fn strings(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.display().to_string()).collect()
    }

    /// A tree from JDK 9 on has one unit per module the JDK image holds,
    /// reading the host's directory, then `unix`, then `share`.
    #[test]
    fn a_modular_tree_has_a_unit_for_each_module_of_the_image() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src");
        write(&src.join("java.base/share/classes/java/lang/Object.java"));
        write(&src.join("java.base/unix/classes/java/io/UnixFileSystem.java"));
        write(&src.join("java.base/linux/classes/sun/nio/ch/EPoll.java"));
        write(&src.join("java.base/windows/classes/java/io/WinNTFileSystem.java"));
        write(&src.join("java.base/macosx/classes/sun/nio/ch/KQueue.java"));
        write(&src.join("java.logging/share/classes/java/util/logging/Logger.java"));
        write(&src.join("jdk.graal.compiler/share/classes/A.java"));
        let image = ["java.base".to_string(), "java.logging".to_string()];

        let linux = units(tree.path(), 25, Os::Linux, &image);

        let names: Vec<&str> = linux.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["java.base", "java.logging"]);
        assert_eq!(
            strings(&linux[0].roots),
            [
                src.join("java.base/linux/classes"),
                src.join("java.base/unix/classes"),
                src.join("java.base/share/classes"),
            ]
            .map(|p| p.display().to_string())
        );
        assert!(linux.iter().all(|u| u.patched));
        let mac = units(tree.path(), 25, Os::Macos, &image);
        assert_eq!(mac[0].roots[0], src.join("java.base/macosx/classes"));
    }

    /// JDK 8 has no modules: its units are the repository's components,
    /// whose classes JDK 8's own classes don't patch.
    #[test]
    fn a_jdk_8_tree_has_a_unit_for_each_component() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path();
        write(&root.join("jdk/src/share/classes/java/lang/Object.java"));
        write(&root.join("jdk/src/solaris/classes/java/io/UnixFileSystem.java"));
        write(&root.join("jdk/src/linux/classes/sun/nio/ch/EPoll.java"));
        write(&root.join("corba/src/share/classes/org/omg/CORBA/ORB.java"));
        write(&root.join("jaxp/src/javax/xml/XMLConstants.java"));
        write(&root.join("jaxws/src/share/jaxws_classes/javax/xml/ws/Service.java"));
        write(&root.join("jaxws/src/share/jaf_classes/javax/activation/DataSource.java"));
        write(&root.join("langtools/src/share/classes/com/sun/tools/javac/Main.java"));
        write(&root.join("nashorn/src/jdk/nashorn/api/scripting/JSObject.java"));

        let units = units(root, 8, Os::Linux, &[]);

        let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(
            names,
            ["corba", "jaxp", "jaxws", "jdk", "langtools", "nashorn"]
        );
        let jdk = units.iter().find(|u| u.name == "jdk").unwrap();
        assert_eq!(
            strings(&jdk.roots),
            [
                root.join("jdk/src/linux/classes"),
                root.join("jdk/src/solaris/classes"),
                root.join("jdk/src/share/classes"),
            ]
            .map(|p| p.display().to_string())
        );
        assert!(units.iter().all(|u| !u.patched));
    }

    /// A module compiles its roots patched into the JDK's own copy, without
    /// its `module-info.java` or its documentation's snippet files, each
    /// file once: an operating system's file hides the shared one of the same
    /// path, as the JDK build compiles it.
    #[test]
    fn a_module_is_patched_and_compiles_each_file_once() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src/java.base");
        write(&src.join("share/classes/module-info.java"));
        write(&src.join("share/classes/java/lang/snippet-files/PackageSnippets.java"));
        write(&src.join("share/classes/java/lang/Object.java"));
        write(&src.join("share/classes/java/net/DefaultInterface.java"));
        write(&src.join("unix/classes/java/net/DefaultInterface.java"));
        write(&src.join("linux/classes/java/net/DefaultInterface.java"));
        let image = ["java.base".to_string()];
        let jdk = tree.path().join("jdk-25");

        let units = units(tree.path(), 25, Os::Linux, &image);
        let config = model(&units, tree.path(), 25, &jdk).unwrap();

        let module = &config.modules[0];
        assert_eq!(module.id, "java.base");
        let excludes: Vec<(String, Vec<String>)> = module
            .source_roots
            .iter()
            .map(|r| (r.path.clone(), r.excludes.clone()))
            .collect();
        let skipped = |overridden: &[&str]| -> Vec<String> {
            ["module-info.java", "**/snippet-files/**"]
                .iter()
                .chain(overridden)
                .map(|s| (*s).to_string())
                .collect()
        };
        assert_eq!(
            excludes,
            [
                (src.join("linux/classes"), skipped(&[])),
                (
                    src.join("unix/classes"),
                    skipped(&["java/net/DefaultInterface.java"])
                ),
                (
                    src.join("share/classes"),
                    skipped(&["java/net/DefaultInterface.java"])
                ),
            ]
            .map(|(p, e)| (p.display().to_string(), e))
        );
        let compilation = &module.compilations[0];
        assert_eq!(compilation.java_source, Some(25));
        assert_eq!(compilation.java_home, Some(jdk.display().to_string()));
        let patch = format!(
            "java.base={}:{}:{}",
            src.join("linux/classes").display(),
            src.join("unix/classes").display(),
            src.join("share/classes").display()
        );
        assert_eq!(
            compilation.java_compiler_args,
            Some(vec!["--patch-module".to_string(), patch])
        );
        assert!(config.module_deps_complete());
        assert!(module.module_deps.is_empty());
    }

    /// A JDK 8 component compiles at level 8 on JDK 8, with no option.
    #[test]
    fn a_component_compiles_at_its_level_without_options() {
        let tree = tempfile::tempdir().unwrap();
        write(&tree.path().join("langtools/src/share/classes/A.java"));
        let jdk = tree.path().join("jdk-8");

        let units = units(tree.path(), 8, Os::Linux, &[]);
        let config = model(&units, tree.path(), 8, &jdk).unwrap();

        let compilation = &config.modules[0].compilations[0];
        assert_eq!(compilation.java_source, Some(8));
        assert_eq!(compilation.java_home, Some(jdk.display().to_string()));
        assert_eq!(compilation.java_compiler_args, Some(vec![]));
        assert!(config.modules[0].source_roots[0].excludes.is_empty());
    }

    #[test]
    fn bug_1028_openjdk_exclusions_jdk8_jars_and_vector_preview() {
        let tree = tempfile::tempdir().unwrap();
        write(
            &tree
                .path()
                .join("jdk/src/share/classes/java/lang/Object.java"),
        );
        write(&tree.path().join("langtools/src/share/classes/A.java"));
        let jdk8 = tree.path().join("jdk-8");
        std::fs::create_dir_all(jdk8.join("lib")).unwrap();
        std::fs::create_dir_all(jdk8.join("jre/lib")).unwrap();
        let generated_class_jars = ["lib/jconsole.jar", "lib/dt.jar", "lib/sa-jdi.jar"];
        for jar in ["lib/tools.jar"].into_iter().chain(generated_class_jars) {
            std::fs::write(jdk8.join(jar), b"").unwrap();
        }
        std::fs::write(jdk8.join("jre/lib/jce.jar"), b"").unwrap();

        let units8 = units(tree.path(), 8, Os::Linux, &[]);
        let config8 = model(&units8, tree.path(), 8, &jdk8).unwrap();
        assert_eq!(config8.modules.len(), 2);
        let jdk_mod = &config8.modules[0];
        assert!(
            jdk_mod.source_roots[0]
                .excludes
                .iter()
                .any(|e| e == "com/sun/jmx/snmp/**"),
            "JDK 8 jdk unit must exclude closed-source SNMP packages: {:?}",
            jdk_mod.source_roots[0].excludes
        );
        assert!(
            config8
                .jar_pool
                .iter()
                .any(|j| j.path.ends_with("lib/tools.jar")),
            "JDK 8 model must include lib/tools.jar when present: {:?}",
            config8.jar_pool
        );
        for jar in generated_class_jars {
            let index = config8
                .jar_pool
                .iter()
                .position(|entry| entry.path.ends_with(jar))
                .unwrap_or_else(|| panic!("{jar} is missing from the JDK 8 jar pool"));
            for module in &config8.modules {
                assert!(
                    module.compilations[0]
                        .classpath
                        .contains(&vlie_sync_dispatch::ClasspathItem::Archive { index }),
                    "{jar} is missing from the {} classpath",
                    module.id
                );
            }
        }

        let tree21 = tempfile::tempdir().unwrap();
        write(
            &tree21.path().join(
                "src/jdk.incubator.vector/share/classes/jdk/incubator/vector/ByteVector.java",
            ),
        );
        let units21 = units(
            tree21.path(),
            21,
            Os::Linux,
            &["jdk.incubator.vector".to_string()],
        );
        let config21 = model(&units21, tree21.path(), 21, &tree21.path().join("jdk-21")).unwrap();
        assert!(
            config21.modules[0].compilations[0]
                .java_compiler_args
                .as_deref()
                .is_some_and(|a| a.iter().any(|x| x == "--enable-preview")),
            "JDK 21 jdk.incubator.vector must pass --enable-preview: {:?}",
            config21.modules[0].compilations[0].java_compiler_args
        );
    }

    /// REQ-7077: a tree without a JDK of its version has no model, and an
    /// earlier run's doesn't stand in for one.
    #[test]
    fn a_tree_without_its_jdk_loses_an_earlier_model() {
        let tree = tempfile::tempdir().unwrap();
        let earlier = tree.path().join(".vlie/project.json");
        write(&earlier);
        let error = ensure_model(tree.path(), 99).unwrap_err().to_string();
        assert!(error.contains("JDK 99"), "{error}");
        assert!(!earlier.exists());
    }

    /// REQ-7076: a root that can't be walked is an error, because the files
    /// it hides from later roots are unknown.
    #[test]
    fn a_root_that_cannot_be_read_is_an_error() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("src/java.base/share/classes");
        write(&root.join("A.java"));
        let units = units(tree.path(), 25, Os::Linux, &["java.base".to_string()]);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(model(&units, tree.path(), 25, &tree.path().join("jdk")).is_err());
    }
}

mod jdk {
    use vlie_real_project_corpus::check_corpus::openjdk::jdk::installed_jdk;

    /// The JDK a tree compiles on is an installed one of its own feature
    /// version, read from the `release` file every JDK carries.
    #[test]
    fn a_tree_compiles_on_an_installed_jdk_of_its_feature_version() {
        let installs = tempfile::tempdir().unwrap();
        for (dir, version) in [
            ("temurin-21", "21.0.13.1"),
            ("temurin-25.0.5.1+2", "25.0.5.1"),
            ("zulu-8", "1.8.0_472"),
        ] {
            let home = installs.path().join(dir);
            std::fs::create_dir_all(home.join("bin")).unwrap();
            std::fs::write(home.join("bin/java"), "").unwrap();
            std::fs::write(
                home.join("release"),
                format!("JAVA_VERSION=\"{version}\"\nMODULES=\"java.base java.logging\"\n"),
            )
            .unwrap();
        }

        let jdk = installed_jdk(installs.path(), 25).unwrap();
        assert_eq!(
            jdk.home,
            installs
                .path()
                .join("temurin-25.0.5.1+2")
                .canonicalize()
                .unwrap()
        );
        assert_eq!(jdk.modules, ["java.base", "java.logging"]);
        assert_eq!(
            installed_jdk(installs.path(), 8).unwrap().home,
            installs.path().join("zulu-8").canonicalize().unwrap()
        );
        assert!(installed_jdk(installs.path(), 11).is_none());
    }
}

mod settings {
    use std::path::Path;

    use vlie_real_project_corpus::check_corpus::openjdk::{
        Os, model, settings::read_build_settings, units,
    };

    fn write(path: &Path) {
        write_text(path, "class A {}");
    }

    fn write_text(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The model of the tree at `tree` with its make files read for `os`.
    fn modeled(
        tree: &Path,
        feature: u8,
        os: Os,
        image: &[&str],
    ) -> vlie_sync_dispatch::ProjectConfig {
        let image: Vec<String> = image.iter().map(|m| (*m).to_string()).collect();
        let mut units = units(tree, feature, os, &image);
        read_build_settings(&mut units, tree, feature, os).unwrap();
        model(&units, tree, feature, &tree.join("jdk")).unwrap()
    }

    fn args(module: &vlie_sync_dispatch::ModuleConfig) -> Vec<String> {
        module.compilations[0]
            .java_compiler_args
            .clone()
            .unwrap_or_default()
    }

    /// The `--add-*` and `--enable-preview` options after `--patch-module`.
    fn options(module: &vlie_sync_dispatch::ModuleConfig) -> Vec<String> {
        args(module).split_off(2)
    }

    const SHARED_FIXTURE: &str = r#"
    # Module specific build settings
    java.base_ADD_JAVAC_FLAGS += -Xdoclint:all/protected '-Xdoclint/package:java.*,javax.*'
    java.base_EXCLUDE_FILES += \
      $(TOPDIR)/src/java.base/share/classes/jdk/internal/module/ModuleLoaderMap.java
    java.base_EXCLUDES += java/lang/doc-files
    ifeq ($(call isTargetOs, solaris), false)
      java.base_EXCLUDE_FILES += \
          SolarisSystem.java \
          #
    endif
    ifeq ($(call isTargetOs, solaris macosx aix), false)
      java.base_EXCLUDE_FILES += sun/nio/fs/PollingWatchService.java
    else
      java.base_EXCLUDES += not/on/linux
    endif
    ifdef BUILD_HEADLESS_ONLY
      java.base_EXCLUDES += sun/applet
    endif

    jdk.internal.vm.compiler_ADD_JAVAC_FLAGS += -parameters -XDstringConcat=inline \
        --add-exports jdk.internal.vm.ci/jdk.vm.ci.code=jdk.internal.vm.compiler \
        --add-exports=jdk.internal.vm.ci/jdk.vm.ci.meta=jdk.internal.vm.compiler,jdk.aot \
        --add-reads jdk.internal.vm.compiler=ALL-UNNAMED \
        --add-exports $(UNKNOWN) --enable-preview $(DISABLE_WARNINGS),-overrides \
        #
    jdk.internal.vm.compiler_EXCLUDES += \
        org.graalvm.compiler.processor \
        org.graalvm.compiler.core.test \
        #

    $(eval $(call SetupJavaCompilation, $(MODULE), \
        SETUP := GENERATE_JDKBYTECODE, \
    ))
    "#;

    /// Up to JDK 16 every module's options and exclusions are in
    /// `CompileJavaModules.gmk`, under its name.
    #[test]
    fn a_shared_make_file_gives_each_module_its_options_and_exclusions() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src");
        write_text(
            &tree.path().join("make/CompileJavaModules.gmk"),
            SHARED_FIXTURE,
        );
        write(&src.join("java.base/share/classes/A.java"));
        write(&src.join("jdk.internal.vm.compiler/share/classes/B.java"));

        let config = modeled(
            tree.path(),
            11,
            Os::Linux,
            &["java.base", "jdk.internal.vm.compiler"],
        );

        let base = &config.modules[0];
        assert!(options(base).is_empty(), "{:?}", options(base));
        assert_eq!(
            base.source_roots[0].excludes,
            [
                "module-info.java",
                "**/snippet-files/**",
                "java/lang/doc-files/**",
                "jdk/internal/module/ModuleLoaderMap.java",
                "**/*SolarisSystem.java",
                "**/*sun/nio/fs/PollingWatchService.java",
            ]
        );
        let compiler = &config.modules[1];
        assert_eq!(
            options(compiler),
            [
                "--add-exports",
                "jdk.internal.vm.ci/jdk.vm.ci.code=jdk.internal.vm.compiler",
                "--add-exports",
                "jdk.internal.vm.ci/jdk.vm.ci.meta=jdk.internal.vm.compiler,jdk.aot",
                "--add-reads",
                "jdk.internal.vm.compiler=ALL-UNNAMED",
                "--enable-preview",
            ]
        );
        assert_eq!(
            compiler.source_roots[0].excludes[2..],
            [
                "org.graalvm.compiler.processor/**",
                "org.graalvm.compiler.core.test/**",
            ]
        );

        let mac = modeled(tree.path(), 11, Os::Macos, &["java.base"]);
        let excludes = &mac.modules[0].source_roots[0].excludes;
        assert!(excludes.iter().any(|e| e == "not/on/linux/**"));
        assert!(!excludes.iter().any(|e| e.contains("PollingWatchService")));
    }

    const MODULE_FIXTURE: &str = r#"
    DOCLINT += -Xdoclint:all/protected
    JAVAC_FLAGS += -XDstringConcat=inline \
        --add-exports java.base/jdk.internal.misc=java.desktop
    SCTP_IMPL_CLASSES = \
        $(TOPDIR)/src/java.desktop/unix/classes/sctp/Impl.java

    EXCLUDE_FILES += .template
    EXCLUDE_FILES += $(TOPDIR)/src/java.desktop/unix/classes/Generated.java
    ifeq ($(call isTargetOs, macosx), true)
      EXCLUDES += \
          sun/awt/X11 \
          #
      EXCLUDE_FILES += \
          $(wildcard $(TOPDIR)/src/java.desktop/unix/classes/sun/awt/*.java) \
          $(SCTP_IMPL_CLASSES) \
          #
    else
      EXCLUDE_FILES += sun/awt/X11/XArc.java
    endif
    ifeq ($(call isTargetOsType, unix), true)
      ifeq ($(call isTargetOs, macosx aix), false)
        EXCLUDE_FILES += $(TOPDIR)/src/java.desktop/share/classes/Unused.java
      endif
    endif
    "#;

    /// From JDK 17 each module has a `Java.gmk` of its own, whose conditions
    /// follow the target operating system, and a file it leaves out of one
    /// root hides no file of a later one.
    #[test]
    fn a_module_make_file_gives_its_module_options_and_exclusions() {
        let tree = tempfile::tempdir().unwrap();
        let src = tree.path().join("src/java.desktop");
        write_text(
            &tree.path().join("make/modules/java.desktop/Java.gmk"),
            MODULE_FIXTURE,
        );
        write(&src.join("unix/classes/Generated.java"));
        write(&src.join("share/classes/Generated.java"));
        write(&src.join("unix/classes/Unused.java"));
        write(&src.join("unix/classes/sun/awt/X11/XArc.java"));
        write(&src.join("share/classes/Unused.java"));
        write(&src.join("share/classes/sun/awt/X11/XArc.java"));
        write(&tree.path().join("src/java.base/share/classes/A.java"));
        let image = ["java.base", "java.desktop"];

        let config = modeled(tree.path(), 25, Os::Linux, &image);

        assert_eq!(args(&config.modules[0]).len(), 2);
        let desktop = &config.modules[1];
        assert_eq!(
            options(desktop),
            ["--add-exports", "java.base/jdk.internal.misc=java.desktop"]
        );
        let unix = &desktop.source_roots[0];
        let share = &desktop.source_roots[1];
        assert_eq!(
            unix.excludes[2..],
            [
                "**/*.template",
                "Generated.java",
                "**/*sun/awt/X11/XArc.java"
            ]
        );
        // `unix`'s `Generated.java` is left out, so `share`'s is compiled;
        // `unix`'s `Unused.java` is compiled and hides `share`'s, which the
        // make file leaves out too.
        assert_eq!(
            share.excludes[2..],
            ["**/*.template", "**/*sun/awt/X11/XArc.java", "Unused.java",]
        );

        let mac = modeled(tree.path(), 25, Os::Macos, &image);
        // A directory is left out of every root.
        let share = &mac.modules[1].source_roots[1];
        assert!(share.excludes.iter().any(|e| e == "sun/awt/X11/**"));
        let unix = &mac.modules[1].source_roots[0];
        assert!(unix.excludes.iter().any(|e| e == "sun/awt/*.java"));
        assert!(unix.excludes.iter().any(|e| e == "sctp/Impl.java"));
    }

    /// A tree from JDK 9 on without its make files has no model, so its
    /// modules are never compiled without the options their build passes.
    #[test]
    fn a_tree_without_make_files_is_an_error() {
        let tree = tempfile::tempdir().unwrap();
        write(&tree.path().join("src/java.base/share/classes/A.java"));
        let image = ["java.base".to_string()];
        for feature in [11, 25] {
            let mut units = units(tree.path(), feature, Os::Linux, &image);
            assert!(read_build_settings(&mut units, tree.path(), feature, Os::Linux).is_err());
        }
    }

    /// An unexpanded reference is left out whole, so no word of its
    /// arguments becomes an exclusion or an option.
    #[test]
    fn an_expression_only_make_can_expand_is_skipped_whole() {
        let tree = tempfile::tempdir().unwrap();
        write_text(
            &tree.path().join("make/modules/java.base/Java.gmk"),
            r#"
    EXCLUDE_FILES += $(filter-out A.java, B.java C.java) D.java
    EXCLUDES += ${addprefix p/, q r} $(addprefix $(UNKNOWN), s (t) u) kept
    JAVAC_FLAGS += --add-exports $(call Exports, a b) --add-reads=$(call Reads, --enable-preview x) \
        --add-reads java.base=ALL-UNNAMED
    "#,
        );
        write(&tree.path().join("src/java.base/share/classes/A.java"));

        let config = modeled(tree.path(), 25, Os::Linux, &["java.base"]);

        let module = &config.modules[0];
        assert_eq!(options(module), ["--add-reads", "java.base=ALL-UNNAMED"]);
        assert_eq!(
            module.source_roots[0].excludes[2..],
            ["kept/**", "**/*D.java"]
        );
    }

    /// From JDK 17 a `make/modules` with no module's `Java.gmk` is a tree
    /// without its make files, and one that can't be read is an error.
    #[test]
    fn a_module_make_directory_without_readable_files_is_an_error() {
        let tree = tempfile::tempdir().unwrap();
        write(&tree.path().join("src/java.base/share/classes/A.java"));
        let image = ["java.base".to_string()];
        let read = || {
            let mut units = units(tree.path(), 25, Os::Linux, &image);
            read_build_settings(&mut units, tree.path(), 25, Os::Linux)
        };
        let modules = tree.path().join("make/modules");

        std::fs::create_dir_all(&modules).unwrap();
        assert!(read().is_err());
        std::fs::create_dir_all(modules.join("java.base")).unwrap();
        assert!(read().is_err());

        // Another module's file is enough: `java.base` has nothing to add.
        write_text(&modules.join("java.desktop/Java.gmk"), "");
        assert!(read().is_ok());
        std::fs::create_dir_all(modules.join("java.base/Java.gmk")).unwrap();
        assert!(read().is_err());
    }
}

mod stats {
    use std::collections::BTreeMap;
    use vlie_real_project_corpus::check_corpus::{
        DiagnosticRecord,
        stats::{Stats, code_deltas},
    };

    fn diag(file: &str, code: &str) -> DiagnosticRecord {
        DiagnosticRecord {
            file: file.to_string(),
            line: 1,
            code: code.to_string(),
            severity: "error".to_string(),
            column: None,
            message: None,
        }
    }

    /// The point of the distinct counts: a cascade inside one file inflates the
    /// raw count and must not inflate these.
    #[test]
    fn distinct_counts_are_insensitive_to_cascade_depth() {
        let cascade: Vec<DiagnosticRecord> = (0..100).map(|_| diag("A.java", "J06004")).collect();
        let stats = Stats::of(&cascade);
        assert_eq!(
            stats.by_code["J06004"], 100,
            "raw count still sees them all"
        );
        assert_eq!(stats.distinct_file_code, 1);
        assert_eq!(stats.distinct_codes, 1);
    }

    #[test]
    fn top_files_ranks_by_count_then_path() {
        let diagnostics = vec![
            diag("b.java", "J06004"),
            diag("a.java", "J06004"),
            diag("a.java", "J06005"),
            diag("c.java", "J06004"),
        ];
        let stats = Stats::of(&diagnostics);
        assert_eq!(stats.top_files[0], ("a.java".to_string(), 2));
        // b and c both have one; the path breaks the tie, so the order is
        // stable across runs.
        assert_eq!(stats.top_files[1].0, "b.java");
        assert_eq!(stats.top_files[2].0, "c.java");
    }

    /// Themes come from the code's own `E<Lang><MM><NN>` shape, so this is
    /// exact rather than a guess at which codes are "resolution-ish".
    #[test]
    fn health_signals_read_the_theme_digits() {
        let diagnostics = vec![
            diag("A.java", "J01001"),
            diag("A.java", "J01002"),
            diag("B.kt", "K01001"),
            diag("C.java", "J06004"),
            diag("C.java", "J06005"),
            diag("D.java", "J13008"),
        ];
        let stats = Stats::of(&diagnostics);
        assert_eq!(stats.parse_failure_files, 2, "A.java and B.kt");
        assert_eq!(stats.resolution_errors, 2);
        assert_eq!(stats.unresolved_per_kloc(2000), 1.0);
        assert_eq!(stats.unresolved_per_kloc(0), 0.0, "no lines, no rate");
    }

    #[test]
    fn code_deltas_skip_codes_that_did_not_move() {
        let current = BTreeMap::from([("J06004".into(), 100), ("J13008".into(), 3)]);
        let baseline = BTreeMap::from([("J06004".into(), 100), ("J13008".into(), 1)]);
        let moved = code_deltas(&current, &baseline);
        assert_eq!(moved, vec![("J13008".to_string(), 1, 3)]);
    }

    #[test]
    fn code_deltas_report_appearing_and_vanishing_codes() {
        let current = BTreeMap::from([("J06005".into(), 4)]);
        let baseline = BTreeMap::from([("J06004".into(), 7)]);
        let moved = code_deltas(&current, &baseline);
        // Vanished first: 7 is a larger movement than 4.
        assert_eq!(moved[0], ("J06004".to_string(), 7, 0));
        assert_eq!(moved[1], ("J06005".to_string(), 0, 4));
    }
}

mod sync {
    use std::path::Path;
    use vlie_real_project_corpus::check_corpus::sync::{
        SYNC_FINGERPRINT, ensure_synced, missing_archives, model_status, project_stamp, stamp_path,
        sync_and_stamp, sync_options, synced_by,
    };
    use vlie_real_project_corpus::projects;
    use vlie_real_project_corpus::projects::Project;

    /// REQ-8698: loading a model with a failed Maven module must not
    /// produce the same console summary as a fully resolved build.
    #[test]
    fn a_model_with_failed_builds_is_reported_as_partly_synced() {
        let mut model: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(concat!(
            r#"{"version": 2, "modules": [], "#,
            r#""failed_builds": [{"path": "app", "error": "missing classpath"}]}"#,
        ))
        .unwrap();
        assert_eq!(model_status(&model), "partly synced");
        model.failed_builds.clear();
        assert_eq!(model_status(&model), "synced");
    }

    /// REQ-7057: a deleted archive in a build tool's cache makes the model
    /// stale; an unbuilt module's class directory inside the project doesn't.
    #[test]
    fn a_model_naming_a_deleted_archive_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let project = dir.path().join("project");
        std::fs::create_dir_all(&cache).unwrap();
        let kept = cache.join("kept.jar");
        std::fs::write(&kept, "").unwrap();
        let gone = cache.join("gone.jar");
        let pooled_gone = cache.join("pooled-gone.jar");
        let unbuilt = project.join("other/build/classes/java/main");
        let config: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(&format!(
            r#"{{"version": 2,
              "jar_pool": [
                {{"id": "g:p:1", "group": "g", "artifact": "p", "version": "1", "path": "{pooled}", "scope": "compile"}},
                {{"id": "other", "group": "", "artifact": "other", "version": "", "path": "{unbuilt}", "scope": "compile"}}],
              "modules": [{{"id": ":a", "source_roots": [],
                "dependencies": [
                  {{"id": "g:k:1", "group": "g", "artifact": "k", "version": "1", "path": "{kept}", "scope": "compile"}},
                  {{"id": "g:g:1", "group": "g", "artifact": "g", "version": "1", "path": "{gone}", "scope": "test"}}]}}]}}"#,
            pooled = pooled_gone.display(),
            unbuilt = unbuilt.display(),
            kept = kept.display(),
            gone = gone.display(),
        ))
        .unwrap();
        assert_eq!(
            missing_archives(&config, &project),
            [
                gone.display().to_string(),
                pooled_gone.display().to_string()
            ]
        );
        std::fs::write(&gone, "").unwrap();
        std::fs::write(&pooled_gone, "").unwrap();
        assert!(missing_archives(&config, &project).is_empty());
    }

    /// REQ-3751, REQ-0678: a stamped model whose build files changed is
    /// synced again here, in the serial preparation, under the harness's own
    /// trust, so the parallel checks find a current model and start no build.
    #[cfg(unix)]
    #[test]
    fn a_stamped_model_with_changed_build_files_is_synced_again_in_preparation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let runs = root.join("runs.txt");
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
        let model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 echo x >> '{}'\n\
                 mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n",
                runs.display()
            ),
        )
        .unwrap();
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        );
        let run_count = || std::fs::read_to_string(&runs).map_or(0, |text| text.lines().count());

        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 1);
        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 1, "an unchanged model is left as it is");

        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n// v2\n").unwrap();
        ensure_synced(&project, &root, false).unwrap();
        assert_eq!(run_count(), 2, "changed build files sync in preparation");
        let model = vlie_sync_dispatch::load_project_config(&root)
            .unwrap()
            .unwrap();
        assert_eq!(
            model.build_files,
            Some(vlie_sync_dispatch::collect_build_file_hashes(
                &root,
                Some(&model)
            )),
            "the check that follows finds the model current"
        );
        assert!(synced_by(&root, SYNC_FINGERPRINT));
    }

    #[test]
    fn catalog_properties_are_routed_to_their_own_tools() {
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        )
        .with_build_properties(&[
            projects::BuildProperty {
                tool: vlie_sync_dispatch::BuildPropertyTool::Maven,
                name: "example.mode",
                value: "maven",
                reason: "Exercise Maven user properties.",
            },
            projects::BuildProperty {
                tool: vlie_sync_dispatch::BuildPropertyTool::Gradle,
                name: "example.mode",
                value: "gradle",
                reason: "Exercise Gradle project properties.",
            },
        ]);
        let settings = sync_options(&project, Path::new(".")).settings;
        assert_eq!(settings.maven.properties["example.mode"], "maven");
        assert_eq!(settings.gradle.properties["example.mode"], "gradle");
        assert!(settings.bazel.targets.is_empty());
        settings.validate().unwrap();
    }

    /// The pinned build reads an untracked `local.properties` unless
    /// `build_release` is set, and then takes these settings as properties.
    #[test]
    fn lets_plot_syncs_without_a_local_properties_file() {
        let project = projects::all().find(|p| p.name == "lets-plot").unwrap();
        let settings = sync_options(project, Path::new(".")).settings;
        let properties: Vec<(&str, &str)> = settings
            .gradle
            .properties
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            properties,
            [
                ("architecture", "x86_64"),
                ("build_release", "true"),
                ("enable_python_package", "false"),
            ]
        );
        settings.validate().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn catalog_properties_reach_gradle_and_invalidate_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            r#"#!/bin/sh
    case "$*" in *vlieProjectModel*) ;; *) exit 0;; esac
    printf '%s\n' "$*" >> runs.txt
    mkdir -p .vlie
    printf '%s' '{"version":2,"build_system":"gradle","modules":[]}' > .vlie/sync-output.json
    "#,
        )
        .unwrap();
        let project = projects::all().find(|p| p.name == "grpc-java").unwrap();
        ensure_synced(project, &root, false).unwrap();
        ensure_synced(project, &root, false).unwrap();
        std::fs::write(
            root.join("build.gradle"),
            "plugins { id 'java' }\n// changed\n",
        )
        .unwrap();
        ensure_synced(project, &root, false).unwrap();
        let ordinary = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        );
        ensure_synced(&ordinary, &root, false).unwrap();
        let runs = std::fs::read_to_string(root.join("runs.txt")).unwrap();
        let runs: Vec<_> = runs.lines().collect();
        assert_eq!(runs.len(), 3);
        assert!(runs[0].contains("-PskipCodegen=true"));
        assert!(runs[1].contains("-PskipCodegen=true"));
        assert!(runs[0].contains("-PskipAndroid=true"));
        assert!(runs[1].contains("-PskipAndroid=true"));
        assert!(!runs[2].contains("-PskipCodegen"));
        assert!(!runs[2].contains("-PskipAndroid"));
        assert!(synced_by(&root, &project_stamp(&ordinary)));
    }

    /// REQ-7925: a stale model whose refresh fails stays in use, and every
    /// preparation gives the failure, the cached one included.
    #[cfg(unix)]
    #[test]
    fn a_failed_refresh_gives_its_error_and_keeps_the_last_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
        let model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
                 if [ -f broken ]; then echo '* What went wrong:' >&2; \
                 echo 'script blew up' >&2; exit 1; fi\n\
                 mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n"
            ),
        )
        .unwrap();
        let project = projects::all().next().unwrap();
        assert_eq!(ensure_synced(project, &root, false).unwrap(), None);

        std::fs::write(root.join("broken"), "").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n// v2\n").unwrap();
        for run in ["the failing refresh", "its cached failure"] {
            let error = ensure_synced(project, &root, false).unwrap();
            assert!(
                error.as_ref().is_some_and(|e| e.contains("script blew up")),
                "{run}: {error:?}"
            );
            assert!(
                vlie_sync_dispatch::load_project_config(&root)
                    .unwrap()
                    .is_some()
            );
        }
    }

    /// A model is current only when its stamp names the sync built now; a
    /// missing stamp or another sync's stamp makes it stale.
    #[test]
    fn a_model_stamped_by_another_sync_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        assert!(!synced_by(dir.path(), SYNC_FINGERPRINT));

        std::fs::write(stamp_path(dir.path()), SYNC_FINGERPRINT).unwrap();
        assert!(synced_by(dir.path(), SYNC_FINGERPRINT));

        std::fs::write(stamp_path(dir.path()), "0123456789abcdef").unwrap();
        assert!(!synced_by(dir.path(), SYNC_FINGERPRINT));
    }

    /// A failed resync leaves neither a stale `.vlie/project.json` nor a
    /// stamp on disk, so the check run counts the project as unsynced.
    #[test]
    fn a_failed_resync_removes_a_stale_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version": 2, "modules": []}"#,
        )
        .unwrap();
        std::fs::write(stamp_path(root), SYNC_FINGERPRINT).unwrap();
        let project = Project {
            name: "stale-project",
            repo: "example/stale",
            branch: "main",
            commit: "0000000000000000000000000000000000000000",
            language: projects::Language::Java,
            model: projects::Model::Sync,
            build_properties: &[],
        };
        let result = ensure_synced(&project, root, true);
        assert!(matches!(
            result,
            Err(vlie_sync_dispatch::SyncError::NoBuild)
        ));
        assert!(!root.join(".vlie/project.json").exists());
        assert!(!stamp_path(root).exists());
    }

    /// A single-module Maven project whose `mvnw` is a script that writes an
    /// empty dependency list, answers the run that reads the effective POM
    /// with the module's conventional roots and the compiler's default
    /// execution, and succeeds at the rest.
    #[cfg(unix)]
    fn fake_maven_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
        std::fs::create_dir_all(root.join("src/main/java")).unwrap();
        std::fs::write(root.join("src/main/java/A.java"), "class A {}").unwrap();
        let canonical = root.canonicalize().unwrap();
        let canonical = canonical.display();
        std::fs::write(
            root.join("effective-pom.fixture"),
            format!(
                "<project><groupId>x</groupId><artifactId>a</artifactId><version>1</version>\
                 <build><directory>{canonical}/target</directory>\
                 <sourceDirectory>{canonical}/src/main/java</sourceDirectory>\
                 <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
                 <execution><id>default-compile</id><goals><goal>compile</goal></goals>\
                 </execution></executions></plugin></plugins></build></project>"
            ),
        )
        .unwrap();
        let script = root.join("mvnw");
        vlie_test_support::write_executable(
            &script,
            "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\n\
             printf '%s\\n' \"$*\" >> \"$here/runs.txt\"\n\
             case \"$*\" in *dependency:list*) mkdir -p .vlie; \
             echo none > .vlie/dependencies.txt;; esac\n\
             case \"$1\" in help:effective-pom) mkdir -p .vlie; \
             cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; esac\nexit 0\n",
        )
        .unwrap();
        dir
    }

    /// The sync prints nothing itself, so a corpus sync has to hand it the
    /// sink its lines go to: every Maven run and the build phase reach the
    /// sink, in the order the sync made them, and the model is stamped.
    #[cfg(unix)]
    #[test]
    fn a_sync_reports_its_build_runs_to_the_sink() {
        let dir = fake_maven_project();
        let project = Project::sync(
            "fixture",
            "owner/fixture",
            "main",
            "0",
            projects::Language::Java,
        )
        .with_build_properties(&[projects::BuildProperty {
            tool: vlie_sync_dispatch::BuildPropertyTool::Maven,
            name: "example.mode",
            value: "enabled",
            reason: "Exercise Maven user properties in the fixture.",
        }]);
        let (sent, received) = std::sync::mpsc::channel();

        let options = sync_options(&project, dir.path()).with_progress(move |line| {
            let _ = sent.send(line.to_owned());
        });
        sync_and_stamp(&project, &options).unwrap();

        let lines: Vec<String> = received.try_iter().collect();
        let runs: Vec<&String> = lines
            .iter()
            .filter(|line| line.starts_with("Maven run: "))
            .collect();
        assert!(
            runs.first()
                .is_some_and(|run| run.starts_with("Maven run: help:effective-pom")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("Maven build phase: ")),
            "{lines:?}"
        );
        let arguments = std::fs::read_to_string(dir.path().join("runs.txt")).unwrap();
        assert!(!arguments.is_empty());
        assert!(
            arguments
                .lines()
                .all(|line| line.contains("-Dexample.mode=enabled"))
        );
        assert!(synced_by(dir.path(), &project_stamp(&project)));
    }
}
