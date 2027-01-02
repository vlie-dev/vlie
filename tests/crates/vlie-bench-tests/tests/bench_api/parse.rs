// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use vlie_bench::bench::parse::{
    BenchMode, BenchStats, Language, ParseArgs, SourceFiles, compute_stats, diet_speedup,
    mode_label, parse_figures, pass_order, render_comparison, render_summary, run, run_in,
    run_passes,
};
use vlie_bench_harness::record::{Record, Unit};
use vlie_parse_queries::ParseMode;

#[test]
fn language_from_name_parses_correctly() {
    assert!(Language::from_name("kotlin").is_ok());
    assert!(Language::from_name("kt").is_ok());
    assert!(Language::from_name("java").is_ok());
    assert!(Language::from_name("rust").is_err());
}

#[test]
fn language_extensions_match_expected() {
    assert_eq!(Language::Kotlin.extensions(), &["kt", "kts"]);
    assert_eq!(Language::Java.extensions(), &["java"]);
}

#[test]
fn compute_stats_with_single_sample() {
    let mut d = vec![Duration::from_millis(100)];
    let stats = compute_stats(
        &mut d,
        &SourceFiles::from_entries(vec![("a".into(), "x".into())]),
        "test",
    );
    assert_eq!(stats.best, Duration::from_millis(100));
    assert_eq!(stats.median, Duration::from_millis(100));
    assert_eq!(stats.file_count, 1);
}

#[test]
fn compute_stats_with_odd_count() {
    let mut d = vec![
        Duration::from_millis(300),
        Duration::from_millis(100),
        Duration::from_millis(200),
    ];
    let stats = compute_stats(
        &mut d,
        &SourceFiles::from_entries(vec![("a".into(), "x".into()); 3]),
        "test",
    );
    assert_eq!(stats.best, Duration::from_millis(100));
    assert_eq!(stats.median, Duration::from_millis(200));
}

#[test]
fn compute_stats_with_even_count() {
    let mut d = vec![
        Duration::from_millis(400),
        Duration::from_millis(100),
        Duration::from_millis(300),
        Duration::from_millis(200),
    ];
    let stats = compute_stats(
        &mut d,
        &SourceFiles::from_entries(vec![("a".into(), "x".into()); 4]),
        "test",
    );
    assert_eq!(stats.best, Duration::from_millis(100));
    assert_eq!(stats.median, Duration::from_millis(300));
}

#[test]
fn source_files_total_mb_sums_correctly() {
    let sf = SourceFiles::from_entries(vec![("a".into(), "hello".into())]);
    assert!((sf.total_mb() - 4.768e-6).abs() < 1e-8);
}

fn stats(median_ms: u64) -> BenchStats {
    BenchStats {
        median: Duration::from_millis(median_ms),
        best: Duration::from_millis(median_ms),
        total_mb: 1.0,
        file_count: 1,
        parser_name: "test".into(),
    }
}

#[test]
fn mode_defaults_to_full_and_expands_to_parse_modes() {
    assert_eq!(BenchMode::default(), BenchMode::Full);
    assert_eq!(BenchMode::Full.parse_modes(), [ParseMode::Full]);
    assert_eq!(BenchMode::Diet.parse_modes(), [ParseMode::Diet]);
    assert_eq!(
        BenchMode::Compare.parse_modes(),
        [ParseMode::Full, ParseMode::Diet]
    );
    assert_eq!(mode_label(ParseMode::Full), "full");
    assert_eq!(mode_label(ParseMode::Diet), "diet");
}

#[test]
fn compare_alternates_which_mode_runs_first() {
    let modes = BenchMode::Compare.parse_modes();
    assert_eq!(pass_order(modes, 0), [ParseMode::Full, ParseMode::Diet]);
    assert_eq!(pass_order(modes, 1), [ParseMode::Diet, ParseMode::Full]);
    assert_eq!(pass_order(modes, 2), [ParseMode::Full, ParseMode::Diet]);
}

#[test]
fn diet_speedup_is_full_over_diet() {
    assert!((diet_speedup(&stats(300), &stats(100)) - 3.0).abs() < 1e-9);
    assert!(diet_speedup(&stats(100), &stats(200)) < 1.0);
}

#[test]
fn run_passes_records_one_duration_per_mode_and_iteration() {
    let sources =
        SourceFiles::from_entries(vec![("A.java".into(), "class A { void f() { } }".into())]);
    let modes = BenchMode::Compare.parse_modes();
    let durations = run_passes(&sources, &Language::Java, modes, 3, "iter");
    assert_eq!(durations.len(), 2);
    assert!(durations.iter().all(|d| d.len() == 3));
}

#[test]
fn run_rejects_zero_iterations() {
    let args = ParseArgs {
        lang: "java".into(),
        dir: Some(PathBuf::from(".")),
        iterations: 0,
        warmup: 0,
        mode: BenchMode::Compare,
        label: None,
    };
    let error = run(args).expect_err("zero iterations");
    assert!(error.to_string().contains("--iterations"));
}

#[test]
fn default_corpus_dir_matches_corpus_download_layout() {
    let root = Path::new("/workspace");
    assert_eq!(
        Language::Kotlin.default_dir(root),
        root.join("tests/.cache/kotlin")
    );
    assert_eq!(
        Language::Java.default_dir(root),
        root.join("tests/.cache/java")
    );
}

#[test]
fn run_in_writes_record_with_mode_iterations_and_conditions() {
    let root = tempfile::tempdir().unwrap();
    let corpus = root.path().join("tests/.cache/kotlin");
    fs::create_dir_all(&corpus).unwrap();
    let source = "class A { fun f(): Int = 1 }\n";
    let script = "println(1)\n";
    fs::write(corpus.join("A.kt"), source).unwrap();
    fs::write(corpus.join("build.gradle.kts"), script).unwrap();

    let args = ParseArgs {
        lang: "kotlin".into(),
        dir: None,
        iterations: 3,
        warmup: 1,
        mode: BenchMode::Compare,
        label: Some("parse-test".into()),
    };
    let saved = run_in(args, root.path()).unwrap();
    assert!(saved.is_file());

    let record = Record::load(root.path(), saved.to_str().unwrap()).unwrap();
    assert_eq!(record.kind, "parse");
    assert_eq!(record.label, "parse-test");
    assert!(!record.conditions.machine.is_empty());
    assert!(!record.conditions.profile.is_empty());
    assert_eq!(record.projects.len(), 1);
    let project = &record.projects[0];
    assert_eq!(project.name, "kotlin (compare)");
    assert_eq!(project.figure("full").unwrap().samples.len(), 3);
    assert_eq!(project.figure("diet").unwrap().samples.len(), 3);
    assert_eq!(project.figure("iterations").unwrap().samples, [3.0]);
    assert_eq!(project.figure("files").unwrap().samples, [2.0]);
    let bytes = project.figure("bytes").unwrap();
    assert_eq!(bytes.unit, Unit::Count);
    assert_eq!(bytes.samples, [(source.len() + script.len()) as f64]);
}

#[test]
fn run_in_fails_when_corpus_directory_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let args = ParseArgs {
        lang: "kotlin".into(),
        dir: None,
        iterations: 1,
        warmup: 0,
        mode: BenchMode::Full,
        label: None,
    };
    let error = run_in(args, root.path()).unwrap_err();
    assert!(error.to_string().contains("does not exist"), "{error}");
}

#[test]
fn diet_speedup_handles_zero_duration() {
    assert_eq!(diet_speedup(&stats(10), &stats(0)), 0.0);
}

#[test]
fn the_summary_reports_throughput_by_the_median() {
    let stats = BenchStats {
        median: Duration::from_millis(500),
        best: Duration::from_millis(250),
        total_mb: 2.0,
        file_count: 10,
        parser_name: "java".into(),
    };
    let out = render_summary(&stats, 2_097_152);
    assert_eq!(
        out,
        "\n--- Summary (vlie java parser) ---\n  Files:      10\n  \
         Total size: 2.00 MB (2097152 bytes)\n  Best:       250.0 ms\n  \
         Median:     500.0 ms\n  Throughput: 4.0 MB/s  (20 files/s)\n"
    );
}

#[test]
fn the_comparison_puts_both_medians_beside_the_speedup() {
    let mut full = stats(200);
    full.total_mb = 2.0;
    let out = render_comparison(&full, &stats(50));
    assert!(out.contains("  full: 200.0 ms  (10.0 MB/s)\n"), "{out}");
    assert!(out.contains("  diet: 50.0 ms  (20.0 MB/s)\n"), "{out}");
    assert!(out.ends_with("  full / diet: 4.00x\n"), "{out}");
    // A median too short to time has no throughput.
    let out = render_comparison(&stats(0), &stats(0));
    assert!(out.contains("  full: 0.0 ms  (0.0 MB/s)\n"), "{out}");
}

#[test]
fn a_record_has_one_timing_figure_per_mode_and_the_corpus_counts() {
    let ms = Duration::from_millis;
    let figures = parse_figures(
        BenchMode::Compare.parse_modes(),
        &[vec![ms(100), ms(200)], vec![ms(50)]],
        2,
        3,
        400,
    );
    let found: Vec<(&str, Unit, Vec<f64>)> = figures
        .iter()
        .map(|f| (f.name.as_str(), f.unit, f.samples.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("full", Unit::Seconds, vec![0.1, 0.2]),
            ("diet", Unit::Seconds, vec![0.05]),
            ("iterations", Unit::Count, vec![2.0]),
            ("files", Unit::Count, vec![3.0]),
            ("bytes", Unit::Count, vec![400.0]),
        ]
    );
}
