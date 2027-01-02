// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_bench_harness::compare::format_mb;
use vlie_bench_harness::install::cache_usage;
use vlie_bench_harness::record::{
    Bound, Conditions, Figure, ProjectRecord, Record, Stats, Unit, benchmark_binary,
    release_binary, revision_with, workspace_root,
};
use vlie_bench_harness::summary::append;
use vlie_core::process::{ProcessOutput, ProcessRequest, ProcessRunner};

#[test]
fn stats_keep_the_extremes_of_the_finite_runs() {
    for (samples, expected) in [
        (&[][..], None),
        (&[f64::NAN, f64::INFINITY], None),
        (&[f64::NAN, 3.0, 1.0, 2.0], Some((1.0, 3.0))),
    ] {
        let got = Stats::of(samples).map(|s| (s.min, s.max));
        assert_eq!(got, expected, "samples: {samples:?}");
    }
}

#[test]
fn a_spread_is_against_the_fastest_run_and_zero_for_a_zero_one() {
    for (min, max, spread) in [
        (2.0, 3.0, 0.5),
        (2.0, 2.0, 0.0),
        (0.0, 3.0, 0.0),
        (-1.0, 3.0, 0.0),
    ] {
        assert_eq!(Stats { min, max }.spread(), spread, "{min}..{max}");
    }
}

#[test]
fn a_count_is_judged_by_its_highest_run_and_the_rest_by_the_lowest() {
    for (unit, expected) in [
        (Unit::Count, 3.0),
        (Unit::Seconds, 1.0),
        (Unit::Bytes, 1.0),
        (Unit::Percent, 1.0),
    ] {
        let figure = Figure::new("f", unit, vec![3.0, 1.0]);
        assert_eq!(figure.measured(), Some(expected), "{unit:?}");
    }
    assert_eq!(Figure::new("f", Unit::Count, vec![]).measured(), None);
}

#[test]
fn each_unit_shows_its_value() {
    for (unit, value, text) in [
        (Unit::Seconds, 0.0125, "12.500 ms"),
        (Unit::Bytes, 2048.0, "2048 bytes"),
        (Unit::Count, 7.0, "7"),
        (Unit::Percent, 9.5, "9.50%"),
    ] {
        assert_eq!(unit.show(value), text, "{unit:?}");
    }
}

#[test]
fn memory_is_shown_in_whole_megabytes_or_a_dash() {
    for (bytes, text) in [
        (None, "-"),
        (Some(0.0), "-"),
        (Some(-1.0), "-"),
        (Some(1_048_576.0), "1 MB"),
        (Some(2_621_440.0), "2 MB"),
        (Some(3_670_016.0), "4 MB"),
    ] {
        assert_eq!(format_mb(bytes), text, "{bytes:?}");
    }
}

fn conditions() -> Conditions {
    Conditions {
        revision: "abc".into(),
        profile: "dist".into(),
        machine: "m".into(),
        runner_class: None,
        cpu_model: None,
        jobs: "auto".into(),
        cache: "warm".into(),
        load: None,
    }
}

#[test]
fn each_condition_but_the_revision_and_load_decides_comparability() {
    let base = conditions();
    type Change = fn(&mut Conditions);
    let changes: [(&str, Change, bool); 7] = [
        ("revision", |c| c.revision = "x".into(), true),
        ("load", |c| c.load = Some("9".into()), true),
        ("machine", |c| c.machine = "x".into(), false),
        ("profile", |c| c.profile = "release".into(), false),
        ("jobs", |c| c.jobs = "1".into(), false),
        ("cache", |c| c.cache = "cold".into(), false),
        ("cpu", |c| c.cpu_model = Some("x".into()), false),
    ];
    for (name, change, comparable) in changes {
        let mut other = base.clone();
        change(&mut other);
        assert_eq!(base.comparable_with(&other), comparable, "{name}");
        assert_eq!(other.comparable_with(&base), comparable, "{name}");
    }
}

#[test]
fn current_conditions_name_the_profile_jobs_and_cache_asked_for() {
    for (jobs, cold, expected) in [
        (None, false, ("auto", "warm")),
        (Some(3), true, ("3", "cold")),
    ] {
        let c = Conditions::current("dist", jobs, cold);
        assert_eq!(c.profile, "dist");
        assert_eq!((c.jobs.as_str(), c.cache.as_str()), expected);
        assert!(c.machine.ends_with(" cores"), "{}", c.machine);
    }
}

fn record(figures: Vec<Figure>) -> Record {
    Record {
        kind: "check".into(),
        label: "l".into(),
        gated: false,
        conditions: conditions(),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "p".into(),
            figures,
        }],
    }
}

#[test]
fn a_checks_only_record_keeps_everything_but_times_and_prints_it() {
    let mut measured = record(vec![
        Figure::new("total", Unit::Seconds, vec![1.0]),
        Figure::new("rss", Unit::Bytes, vec![5.0]),
        Figure::new("errors", Unit::Count, vec![]),
        Figure::new("growth", Unit::Percent, vec![1.0]).with_budget(Bound::at_most(10.0)),
    ]);
    measured.retain_checks();
    let mut out = Vec::new();
    measured.write_checks(&mut out);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "p\n  rss: 5 bytes\n  errors: missing\n  growth: 1.00%\n"
    );
}

#[test]
fn a_project_finds_its_figure_by_the_whole_name() {
    let measured = record(vec![Figure::new("total", Unit::Seconds, vec![1.0])]);
    assert!(measured.projects[0].figure("total").is_some());
    assert!(measured.projects[0].figure("tot").is_none());
}

#[test]
fn a_budget_is_left_out_of_a_figure_without_one() {
    let json = serde_json::to_value(Figure::new("f", Unit::Count, vec![])).unwrap();
    assert!(json.get("budget").is_none());
}

#[test]
fn a_record_is_read_by_name_with_or_without_its_extension() {
    let root = tempfile::tempdir().unwrap();
    let measured = record(vec![]);
    measured.save(root.path()).unwrap();
    for name in ["abc-l", "abc-l.json"] {
        assert_eq!(Record::load(root.path(), name).unwrap(), measured, "{name}");
    }
    assert!(Record::load(root.path(), "abc-other").is_err());
    std::fs::write(root.path().join("target/bench/bad.json"), "{").unwrap();
    let error = Record::load(root.path(), "bad").unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some());
}

/// `git` that answers each subcommand from a script.
struct Git {
    head: (bool, &'static str),
    status: (bool, &'static str),
}

impl ProcessRunner for Git {
    fn output(&self, request: &ProcessRequest) -> std::io::Result<ProcessOutput> {
        assert_eq!(request.program, Path::new("git"));
        assert_eq!(request.current_dir.as_deref(), Some(Path::new("/checkout")));
        let (success, stdout) = match request.args[0].to_str() {
            Some("rev-parse") => self.head,
            _ => self.status,
        };
        Ok(ProcessOutput {
            success,
            code: Some(i32::from(!success)),
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

#[test]
fn a_revision_is_the_short_commit_marked_when_the_tree_has_changes() {
    for (head, status, revision) in [
        ((true, "0123456789ab\n"), (true, ""), "0123456789ab"),
        (
            (true, "0123456789ab\n"),
            (true, " M a\n"),
            "0123456789ab-dirty",
        ),
        ((true, "0123456789ab\n"), (false, "x"), "0123456789ab"),
        ((false, "fatal"), (false, ""), "unknown"),
    ] {
        let git = Git { head, status };
        let got = revision_with(&git, Path::new("/checkout"));
        assert_eq!(got, revision, "head {head:?}, status {status:?}");
    }
}

#[test]
fn a_missing_git_leaves_the_revision_unknown() {
    let runner = vlie_test_mocks::MockProcessRunner::new();
    runner.script_err("git", std::io::ErrorKind::NotFound, "no git");
    assert_eq!(revision_with(&runner, Path::new("/x")), "unknown");
}

#[test]
fn the_workspace_root_holds_this_crates_sources() {
    let root = workspace_root().unwrap();
    assert!(root.join("crates/tools/vlie-bench-harness").is_dir());
}

#[test]
fn the_dist_binary_is_measured_before_the_release_one() {
    let root = tempfile::tempdir().unwrap();
    assert!(benchmark_binary(root.path()).is_err());
    assert!(release_binary(root.path()).is_err());
    let release = root.path().join("target/release/vlie");
    std::fs::create_dir_all(release.parent().unwrap()).unwrap();
    std::fs::write(&release, "").unwrap();
    assert_eq!(
        benchmark_binary(root.path()).unwrap(),
        (release.clone(), "release")
    );
    assert_eq!(
        release_binary(root.path()).unwrap(),
        release.canonicalize().unwrap()
    );
    let dist = root.path().join("target/dist/vlie");
    std::fs::create_dir_all(dist.parent().unwrap()).unwrap();
    std::fs::write(&dist, "").unwrap();
    assert_eq!(benchmark_binary(root.path()).unwrap(), (dist, "dist"));
}

#[test]
fn a_summary_is_appended_without_anything_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.md");
    append(&path, "a").unwrap();
    append(&path, "b").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "ab");
}

/// The notice starts one byte past 10 GiB.
#[test]
fn only_an_install_cache_above_ten_gibibytes_gets_a_notice() {
    const LIMIT: u64 = 10 * 1024 * 1024 * 1024;
    let root = Path::new("cache");
    let mut filesystem = vlie_test_mocks::MockFilesystem::default();
    assert_eq!(cache_usage(root, &filesystem).bytes, 0);
    assert_eq!(cache_usage(root, &filesystem).notice(), None);
    filesystem.add_file(&root.join("one.jar"), 17);
    filesystem.add_file(&root.join("nested/two.jar"), 23);
    filesystem.add_file(Path::new("other/file"), 100);
    assert_eq!(cache_usage(root, &filesystem).bytes, 40);
    filesystem.add_file(&root.join("large.jar"), LIMIT - 40);
    assert_eq!(cache_usage(root, &filesystem).bytes, LIMIT);
    assert_eq!(cache_usage(root, &filesystem).notice(), None);
    filesystem.add_file(&root.join("nested/one-more"), 1);
    let usage = cache_usage(root, &filesystem);
    assert_eq!(usage.path, root);
    assert_eq!(usage.bytes, LIMIT + 1);
    let notice = usage.notice().unwrap();
    assert!(notice.contains("10.7 GB"), "{notice}");
    assert!(notice.contains("--prune"), "{notice}");
}
