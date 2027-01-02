// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;
use vlie_bench::bench::check::{
    CheckArgs, PhaseSample, Sample, cold_is_valid, configure_check, default_label,
    invalid_warnings, parse, phase_rows, project_figures, render_report, run, validate_cold,
};
use vlie_bench::bench::probe::Selected;
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Stats, Unit};

#[test]
fn cold_comparison_rejects_inversion_and_warm_spread() {
    let warm = Stats { min: 2.0, max: 3.0 };
    for (minimum, valid) in [
        (1.0, false),
        (2.0, false),
        (2.5, false),
        (3.0, false),
        (3.1, true),
    ] {
        assert_eq!(
            cold_is_valid(
                Stats {
                    min: minimum,
                    max: minimum
                },
                warm
            ),
            valid,
            "cold minimum {minimum}"
        );
        let project = |samples| ProjectRecord {
            language: None,
            name: "probe".to_string(),
            invalid_reason: None,
            figures: vec![Figure::new("total", Unit::Seconds, samples)],
        };
        let mut cold = project(vec![minimum]);
        validate_cold(&mut cold, &project(vec![warm.min, warm.max])).unwrap();
        assert_eq!(
            cold.invalid_reason.is_none(),
            valid,
            "cold minimum {minimum}"
        );
        assert_eq!(!cold.figures.is_empty(), valid, "cold minimum {minimum}");
    }
}

#[test]
fn phase_report_omits_invalid_projects_and_projects_without_phase_data() {
    let project = |name: &str, figures| ProjectRecord {
        language: None,
        name: name.to_string(),
        invalid_reason: None,
        figures,
    };
    let mut invalid = project("invalid", Vec::new());
    invalid.invalid_reason = Some("cold condition failed".to_string());
    let valid = project(
        "valid",
        vec![Figure::new("phase:parse", Unit::Seconds, vec![1.0])],
    );
    let without_phases = project(
        "no phases",
        vec![Figure::new("total", Unit::Seconds, vec![2.0])],
    );
    assert_eq!(
        phase_rows(&[invalid, valid, without_phases]),
        vec!["  valid              parse 1.000s (0.0%)"]
    );
}

#[test]
fn parse_reads_a_joined_prefetch() {
    let stderr = "\
Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch joined before analysis. No build-system invocation.
  analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
";
    // Above one worker there is no phase record.
    assert!(parse(stderr).unwrap().prefetch_joined);
    let recorded = format!("{stderr}  prefetch joined=true\n");
    assert!(parse(&recorded).unwrap().prefetch_joined);
    for (case, report) in [
        (
            "the Cold run line does not state the join",
            recorded.replace(", prefetch joined before analysis", ""),
        ),
        (
            "the two records disagree",
            recorded.replace("joined=true", "joined=false"),
        ),
        (
            "the record is malformed",
            recorded.replace("joined=true", "joined=yes"),
        ),
        (
            "the size of the source isn't stated",
            stderr.replace("Analyzed 3 file(s)", "Read 3 file(s)"),
        ),
        (
            "no file was analyzed",
            stderr.replace("Analyzed 3 file(s)", "Analyzed 0 file(s)"),
        ),
    ] {
        assert!(parse(&report).is_err(), "{case}");
    }
}

#[test]
fn parse_reads_the_check_report() {
    let stderr = "\
Analyzed 3 file(s), 120 line(s), 0.1 MiB source; 4 classpath jar(s), 9.0 MiB.
Cold run 1.500s = workspace 0.100s + classpath 0.200s + shared warmup 0.050s + prefetch 0.010s + analysis 1.140s, prefetch left in the background. No build-system invocation.
  analysis 1.140s = stub decode 0.140s (12%) + file analysis 1.000s (120 lines/s analyzed).
Phase totals (self time; counted work):
  phase lexing 0.010000s files_lexed=3 tokens_lexed=900
  phase parsing 0.020000s full_parses=3
  prefetch joined=false
Memos: 4096 bytes in 12 memo(s), inline size and metadata only.
";
    let sample = parse(stderr).unwrap();
    assert_eq!(sample.files, 3.0);
    assert_eq!(sample.lines, 120.0);
    assert_eq!(sample.jars, 4.0);
    assert!(!sample.prefetch_joined);
    assert_eq!(sample.total, 1.5);
    assert_eq!(sample.file_analysis, 1.0);
    assert_eq!(sample.stub_decode, 0.14);
    assert_eq!(sample.memos, Some(4096.0));
    assert_eq!(sample.phases.len(), 2);
    assert_eq!(sample.phases[0].name, "lexing");
    assert_eq!(
        sample.phases[0].counts[1],
        ("tokens_lexed".to_string(), 900.0)
    );
}

#[test]
fn run_rejects_zero_runs() {
    let args = CheckArgs {
        project: None,
        runs: 0,
        cold: false,
        jobs: None,
        label: None,
        checks_only: false,
    };
    assert!(run(&args).unwrap_err().to_string().contains("--runs"));
}

#[test]
fn a_run_is_labeled_by_its_cache_mode_and_workers() {
    assert_eq!(default_label("warm", None), "check-warm-jauto");
    assert_eq!(default_label("cold", Some(1)), "check-cold-j1");
}

#[test]
fn the_measured_command_sets_workers_and_phases_only_when_asked() {
    for (jobs, phases, arguments, variables) in [
        (
            None,
            false,
            vec!["check", "--all", "--project", "/p"],
            vec!["VLIE_MEMORY"],
        ),
        (
            Some(1),
            true,
            vec!["check", "--all", "--project", "/p", "--jobs", "1"],
            vec!["VLIE_MEMORY", "VLIE_PHASES"],
        ),
    ] {
        let mut command = Command::new("vlie");
        configure_check(&mut command, Path::new("/p"), jobs, phases);
        let found: Vec<_> = command.get_args().collect();
        assert_eq!(found, arguments, "jobs {jobs:?}");
        let found: Vec<_> = command.get_envs().map(|(name, _)| name).collect();
        assert_eq!(found, variables, "jobs {jobs:?}");
    }
}

fn phase(name: &str, secs: f64, counts: &[(&str, f64)]) -> PhaseSample {
    PhaseSample {
        name: name.to_string(),
        secs,
        counts: counts.iter().map(|&(k, v)| (k.to_string(), v)).collect(),
    }
}

#[test]
fn timings_keep_every_run_and_sizes_and_counters_the_last_one() {
    let first = Sample {
        total: 2.0,
        files: 1.0,
        peak_rss: Some(10.0),
        phases: vec![phase("lexing", 0.5, &[("files_lexed", 1.0)])],
        ..Sample::default()
    };
    let last = Sample {
        total: 1.0,
        files: 3.0,
        lines: 30.0,
        jars: 4.0,
        prefetch_joined: true,
        phases: vec![
            phase("lexing", 0.25, &[("files_lexed", 3.0)]),
            phase("parsing", 0.75, &[]),
        ],
        ..Sample::default()
    };
    let figures = project_figures(&[first, last], vec![7.0, 8.0]);
    let found: Vec<(&str, Unit, Vec<f64>)> = figures
        .iter()
        .map(|f| (f.name.as_str(), f.unit, f.samples.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("total", Unit::Seconds, vec![2.0, 1.0]),
            ("file_analysis", Unit::Seconds, vec![0.0, 0.0]),
            ("stub_decode", Unit::Seconds, vec![0.0, 0.0]),
            ("peak_rss", Unit::Bytes, vec![10.0]),
            ("stub_cache", Unit::Bytes, vec![7.0, 8.0]),
            ("files", Unit::Count, vec![3.0]),
            ("lines", Unit::Count, vec![30.0]),
            ("jars", Unit::Count, vec![4.0]),
            ("prefetch_joined", Unit::Count, vec![1.0]),
            ("phase:lexing", Unit::Seconds, vec![0.5, 0.25]),
            ("count:files_lexed", Unit::Count, vec![3.0]),
            ("phase:parsing", Unit::Seconds, vec![0.75]),
        ]
    );
    assert!(project_figures(&[], Vec::new()).is_empty());
}

#[test]
fn a_report_that_lacks_a_timing_line_is_an_error() {
    let report = "Analyzed 3 file(s), 120 line(s), 1 MiB source; 4 classpath jar(s), 9 MiB.\n\
                  Cold run 1.500s, prefetch joined before analysis.\n\
                  analysis 1.140s = stub decode 0.140s + file analysis 1.000s.\n\
                  \x20 phase lexing 0.010000s files_lexed=3 note flag=x\n\
                  \x20 phase broken\n";
    let sample = parse(report).unwrap();
    assert_eq!(sample.peak_rss, None);
    assert_eq!(sample.memos, None);
    // A line with no time is no phase, and a field with no number no counter.
    assert_eq!(sample.phases.len(), 1);
    assert_eq!(sample.phases[0].counts, [("files_lexed".to_string(), 3.0)]);
    for (case, broken) in [
        (
            "no total",
            report.replace("Cold run 1.500s", "Cold run soon"),
        ),
        (
            "no stub decode",
            report.replace("stub decode 0.140s", "stub decode soon"),
        ),
        (
            "no analysis",
            report.replace("file analysis 1.000s", "file analysis soon"),
        ),
        (
            "no jars",
            report.replace("; 4 classpath", "; four classpath"),
        ),
        ("no lines", report.replace(", 120 line(s)", ", many")),
        ("a phase with no time", report.replace("0.010000s", "soon")),
    ] {
        assert!(parse(&broken).is_err(), "{case}");
    }
}

fn project(name: &str, figures: Vec<Figure>) -> ProjectRecord {
    ProjectRecord {
        language: None,
        invalid_reason: None,
        name: name.to_string(),
        figures,
    }
}

fn selected(name: &str, expect_movement: bool) -> Selected {
    Selected {
        name: name.to_string(),
        language: None,
        dir: name.into(),
        question: "why it is here",
        expect_movement,
    }
}

#[test]
fn the_report_flags_noise_falsification_and_invalid_runs() {
    let seconds = |name: &str, samples: &[f64]| Figure::new(name, Unit::Seconds, samples.to_vec());
    let count = |name: &str, value| Figure::new(name, Unit::Count, vec![value]);
    let mut invalid = project("invalid", Vec::new());
    invalid.invalid_reason = Some("warm".to_string());
    let record = Record {
        kind: "check".into(),
        label: "t".into(),
        gated: false,
        conditions: Conditions::current("debug", None, false),
        projects: vec![
            project(
                "noisy",
                vec![
                    seconds("file_analysis", &[2.0, 2.2]),
                    seconds("phase:parse", &[1.0]),
                    count("lines", 100.0),
                    Figure::new("peak_rss", Unit::Bytes, vec![3.0 * 1048576.0]),
                ],
            ),
            project("steady", vec![seconds("file_analysis", &[1.0, 1.05])]),
            invalid,
        ],
    };
    let out = render_report(
        &record,
        &[
            selected("noisy", true),
            selected("steady", false),
            selected("invalid", true),
        ],
    );
    let row = |name: &str| out.lines().find(|line| line.starts_with(name)).unwrap();
    // 100 lines in 2 s of analysis.
    assert!(row("noisy").contains(" 10.0% "), "{out}");
    assert!(row("noisy").contains(" 50 "), "{out}");
    assert!(row("noisy").contains("3 MB"), "{out}");
    assert!(!row("noisy").contains("falsification"), "{out}");
    // A spread of exactly 5% is not noise, and no memory prints a dash.
    assert!(row("steady").ends_with("falsification"), "{out}");
    assert!(row("steady").contains(" - "), "{out}");
    assert!(
        !out.lines().any(|line| line.starts_with("invalid")),
        "{out}"
    );
    assert!(out.contains("1 project(s) varied more than 5%"), "{out}");
    assert!(out.contains("\n  noisy              10.0%\n"), "{out}");
    assert!(out.contains("Self time per phase"), "{out}");
    assert!(
        out.contains("\n  steady             why it is here\n"),
        "{out}"
    );
    assert_eq!(
        invalid_warnings(&record),
        ["WARNING: invalid: invalid cold measurement: warm"]
    );

    let quiet = Record {
        projects: vec![project("steady", vec![seconds("file_analysis", &[1.0])])],
        ..record
    };
    let out = render_report(&quiet, &[selected("steady", true)]);
    assert!(!out.contains("varied more than"), "{out}");
    assert!(!out.contains("Self time"), "{out}");
    assert!(invalid_warnings(&quiet).is_empty());
}

#[test]
fn a_cold_comparison_needs_both_totals() {
    let total = || vec![Figure::new("total", Unit::Seconds, vec![1.0])];
    let mut cold = project("p", Vec::new());
    let error = validate_cold(&mut cold, &project("p", total())).unwrap_err();
    assert!(error.to_string().contains("cold total"));
    let mut cold = project("p", total());
    let error = validate_cold(&mut cold, &project("p", Vec::new())).unwrap_err();
    assert!(error.to_string().contains("warm total"));
}
