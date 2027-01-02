// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests for real-project result caching, rendering,
//! concurrency bounds, `vlie check` subprocess parsing, merged reports, and
//! end-to-end `check_corpus::run` crash handling.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_real_project_corpus::check_corpus::artifact::{
    ExclusionReport, ProjectArtifact, RunArtifact, SeverityCounts, SyncStatus, current_commit,
};
use vlie_real_project_corpus::check_corpus::baseline::{
    Baseline, BaselineEntry, compare, load_existing_baseline, write_baseline,
};
use vlie_real_project_corpus::check_corpus::cache::{
    CachedRun, binaries_digest, key as cache_key, load as cache_load, path as cache_path,
    store as cache_store,
};
#[cfg(unix)]
use vlie_real_project_corpus::check_corpus::check::run::run_vlie_check;
use vlie_real_project_corpus::check_corpus::check::run::{
    crash_excerpt, parse_peak_rss, relativize, split_time_report,
};
use vlie_real_project_corpus::check_corpus::check::unmeasured_report;
use vlie_real_project_corpus::check_corpus::download::REVISION_FILE;
use vlie_real_project_corpus::check_corpus::environment::{
    Environment, Provenance, VERSION, persisted_machine_id,
};
use vlie_real_project_corpus::check_corpus::stats::{Stats, code_deltas};
#[cfg(unix)]
use vlie_real_project_corpus::check_corpus::sync::{project_stamp, stamp_path};
use vlie_real_project_corpus::check_corpus::{
    Detail, DiagnosticRecord, InFlight, ReportArgs, ReportContext, exit_status, job_count,
    render_delta, render_reports, report_coverage, run_report,
};
#[cfg(unix)]
use vlie_real_project_corpus::projects::Model;
use vlie_real_project_corpus::projects::{Language, Project};

#[cfg(unix)]
use crate::support::vlie_corpus_bin;

fn sample_artifact(name: &str) -> ProjectArtifact {
    ProjectArtifact {
        name: name.into(),
        commit: "0123456789abcdef".into(),
        sync: SyncStatus::Synced,
        model_incomplete: false,
        determinism: false,
        exclusions: vec![],
        download_secs: 0.0,
        sync_secs: 0.0,
        duration_secs: 1.0,
        peak_rss_bytes: 1024,
        cache_hit: false,
        lines: 100,
        counted: 0,
        severities: Some(SeverityCounts::default()),
        by_code: BTreeMap::new(),
        distinct_file_code: 0,
        distinct_codes: 0,
        top_files: vec![],
        parse_failure_files: 0,
        unresolved_per_kloc: 0.0,
        added: 0,
        regressed: false,
        crashed: false,
        panic: None,
        has_baseline: true,
        baseline: 0,
        added_entries: vec![],
        added_diagnostics: vec![],
        fixed: 0,
        fixed_entries: vec![],
        environment: None,
        baseline_stale: None,
        exit_code: Some(0),
        signal: None,
        sync_error: None,
        failed_builds: vec![],
        unresolved_builds: vec![],
    }
}

fn entry(code: &str, file: &str, line: u32) -> BaselineEntry {
    BaselineEntry {
        code: code.into(),
        file: file.into(),
        line,
    }
}

fn diag(code: &str, file: &str, line: u32) -> DiagnosticRecord {
    DiagnosticRecord {
        file: file.into(),
        line,
        code: code.into(),
        severity: "error".into(),
        column: Some(1),
        message: Some("m".into()),
    }
}

#[test]
fn cache_key_rejects_unreadable_baseline_and_distinguishes_missing_from_empty() {
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("proj");
    fs::create_dir(&proj).unwrap();
    fs::write(proj.join(REVISION_FILE), "deadbeef").unwrap();
    let env = Environment {
        version: VERSION,
        machine: "m1".into(),
        toolchain: "linux-aarch64-jdk21".into(),
    };

    // Unreadable baseline (directory instead of file) must return None.
    let dir_baseline = dir.path().join("baseline_dir");
    fs::create_dir(&dir_baseline).unwrap();
    assert_eq!(
        cache_key("bins", &proj, &dir_baseline, "demo", Some(&env)),
        None
    );

    // Missing baseline vs empty baseline file produce distinct cache keys.
    let missing_baseline = dir.path().join("missing.json");
    let empty_baseline = dir.path().join("empty.json");
    fs::write(&empty_baseline, b"").unwrap();
    let k_missing = cache_key("bins", &proj, &missing_baseline, "demo", Some(&env)).unwrap();
    let k_empty = cache_key("bins", &proj, &empty_baseline, "demo", Some(&env)).unwrap();
    assert_ne!(k_missing, k_empty);

    // Missing binary fails binaries_digest.
    assert!(binaries_digest(&dir.path().join("no-vlie")).is_none());
}

#[test]
fn cache_store_and_load_round_trip_and_ignore_corrupt_entries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    let run = CachedRun {
        exit_code: 0,
        lines: 42,
        diagnostics: vec![],
        severities: SeverityCounts::default(),
        duration_secs: 0.5,
        peak_rss_bytes: 2048,
    };
    cache_store(&root, "key-a", &run).unwrap();
    let loaded = cache_load(&root, "key-a").unwrap();
    assert_eq!(loaded.lines, 42);
    assert!(cache_load(&root, "nonexistent").is_none());

    fs::write(cache_path(&root, "corrupt"), "{bad").unwrap();
    assert!(cache_load(&root, "corrupt").is_none());
}

#[test]
fn render_reports_handles_short_commit_hash_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let short = Project::sync("short", "org/short", "main", "abc", Language::Java);
    let report = unmeasured_report(
        &short,
        dir.path(),
        Some("missing JDK 21"),
        None,
        &anyhow::anyhow!("missing JDK 21"),
    );
    let rendered = render_reports(
        vec![(&short, report)],
        &ReportContext {
            previous: None,
            environment: None,
            commit: "head",
            detail: Detail::All,
        },
    );
    assert!(rendered.stdout.contains("short (org/short main at abc)"));
    assert!(rendered.stdout.contains("CRASH:"));
    assert_eq!(rendered.status, 2);
}

#[test]
fn job_count_clamps_zero_cores_and_memory_bounds() {
    assert_eq!(job_count(Some(4), 0, None, None), 1);
    assert_eq!(job_count(None, 0, None, None), 1);
    assert_eq!(job_count(Some(0), 8, None, None), 8);

    let mut prev_art = sample_artifact("heavy");
    prev_art.peak_rss_bytes = 4 * 1024 * 1024 * 1024;
    let prev_run = RunArtifact {
        commit: "c".into(),
        started_unix: 1,
        harness_jobs: 1,
        duration_secs: 1.0,
        observed_codes: BTreeSet::new(),
        projects: vec![prev_art],
    };
    // 16 GiB RAM -> 8 GiB budget -> 8/4 = 2 jobs, capped below 8 cores.
    assert_eq!(
        job_count(None, 8, Some(16 * 1024 * 1024 * 1024), Some(&prev_run)),
        2
    );
    // Tiny RAM clamps to 1.
    assert_eq!(job_count(None, 8, Some(1024), Some(&prev_run)), 1);
}

#[test]
fn in_flight_decrements_on_normal_drop_and_panic_unwind() {
    let active = AtomicUsize::new(0);
    {
        let _guard = InFlight::start(&active);
        assert_eq!(active.load(Ordering::Relaxed), 1);
    }
    assert_eq!(active.load(Ordering::Relaxed), 0);

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = InFlight::start(&active);
        panic!("unwind");
    }));
    assert_eq!(active.load(Ordering::Relaxed), 0);
}

#[test]
fn exit_status_prioritizes_crash_over_regression_over_clean() {
    let mut crashed = sample_artifact("c");
    crashed.crashed = true;
    crashed.signal = Some(9);
    let mut regressed = sample_artifact("r");
    regressed.regressed = true;

    assert_eq!(exit_status(&[regressed.clone(), crashed]), 2);
    assert_eq!(exit_status(&[regressed]), 1);
    assert_eq!(exit_status(&[sample_artifact("ok")]), 0);
}

#[test]
fn render_delta_formats_crash_determinism_other_env_truncation_and_unchanged() {
    let env_a = Environment {
        version: VERSION,
        machine: "a".into(),
        toolchain: "t1".into(),
    };
    let env_b = Environment {
        machine: "b".into(),
        ..env_a.clone()
    };

    let mut crashed = sample_artifact("c");
    crashed.crashed = true;
    crashed.signal = Some(9);
    let (mut out, mut err) = (String::new(), String::new());
    assert!(!render_delta(
        &mut out,
        &mut err,
        &crashed,
        None,
        Some(&env_a)
    ));
    assert!(out.contains("killed by SIGKILL"), "{out}");

    let mut det_ok = sample_artifact("d1");
    det_ok.determinism = true;
    assert!(!render_delta(
        &mut out,
        &mut err,
        &det_ok,
        None,
        Some(&env_a)
    ));
    assert!(out.contains("deterministic across two runs"));

    let mut det_bad = det_ok;
    det_bad.regressed = true;
    assert!(!render_delta(
        &mut out,
        &mut err,
        &det_bad,
        None,
        Some(&env_a)
    ));
    assert!(out.contains("NONDETERMINISTIC"));

    let mut many = sample_artifact("many");
    many.environment = Some(env_a.clone());
    many.counted = 60;
    many.added = 60;
    many.added_entries = (0..60).map(|i| entry("J01001", "A.java", i)).collect();
    many.has_baseline = false;
    many.top_files = vec![("A.java".into(), 60)];
    many.exclusions = vec![ExclusionReport {
        prefix: "gen".into(),
        reason: "generated\nline".into(),
        count: 2,
    }];
    let mut prev_other_env = many.clone();
    prev_other_env.environment = Some(env_b);
    assert!(!render_delta(
        &mut out,
        &mut err,
        &many,
        Some(&prev_other_env),
        Some(&env_a)
    ));
    assert!(out.contains("another or an unknown environment"));
    assert!(out.contains("... and 10 more"));
    assert!(out.contains("no baseline; fixed errors are not compared"));

    assert!(render_delta(
        &mut out,
        &mut err,
        &many,
        Some(&many),
        Some(&env_a)
    ));
    assert!(out.contains("many unchanged (60 counted)"));
    assert!(out.contains("A.java (60)"));
    assert!(out.contains("generated line"));

    let mut cov_art = sample_artifact("cov");
    cov_art.by_code.insert("J01001".into(), 3);
    let cov = report_coverage(&[cov_art]);
    assert!(cov.contains("Observed: J01001"));
}

#[cfg(unix)]
#[test]
fn run_vlie_check_rejects_unusable_output_on_each_validation_branch() {
    const VALID_ANALYZED: &str = "echo 'Analyzed 1 file(s), 10 line(s), 0.0 MiB source' >&2";
    const VALID_SEVERITIES: &str = "echo 'Found 0 error(s), 0 warning(s), 0 information and 0 hint(s) before --min-severity and --limit.' >&2";

    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "missing_severities",
            format!("{VALID_ANALYZED}\nexit 0\n"),
            "gave no counts by severity",
        ),
        (
            "bad_json",
            format!("echo 'not-json'\n{VALID_ANALYZED}\n{VALID_SEVERITIES}\nexit 0\n"),
            "failed to parse diagnostic line",
        ),
        (
            "warn_sev",
            format!(
                "echo '{{\"code\":\"J01001\",\"severity\":\"warning\",\"file\":\"A.java\",\"message\":\"m\",\"range\":{{\"start\":{{\"line\":0,\"character\":0}}}}}}'\n{VALID_ANALYZED}\n{VALID_SEVERITIES}\nexit 0\n"
            ),
            "below `--min-severity error`",
        ),
        (
            "empty_notice",
            format!(
                "echo '{{\"skipped_extensions\":[],\"message\":\"\"}}'\n{VALID_ANALYZED}\n{VALID_SEVERITIES}\nexit 0\n"
            ),
            "empty skipped-extension notice",
        ),
        (
            "zero_lines",
            format!(
                "echo 'Analyzed 0 file(s), 0 line(s), 0.0 MiB source' >&2\n{VALID_SEVERITIES}\nexit 0\n"
            ),
            "reported no analyzed source line",
        ),
        (
            "exit1_no_err",
            format!("{VALID_ANALYZED}\n{VALID_SEVERITIES}\nexit 1\n"),
            "exited with 1, its code for reported errors, and listed no error",
        ),
    ];
    for (name, body, expected_err) in cases {
        let bin = dir.path().join(name);
        vlie_test_support::write_executable(&bin, format!("#!/bin/sh\n{body}")).unwrap();
        let err = run_vlie_check(&bin, dir.path(), 1, None)
            .err()
            .expect("run_vlie_check must fail");
        let msg = format!("{err:#}");
        assert!(
            msg.contains(expected_err),
            "case {name}: expected {expected_err:?}, got: {msg}"
        );
    }

    let missing = dir.path().join("no-vlie");
    let error = run_vlie_check(&missing, dir.path(), 1, None)
        .err()
        .expect("a missing binary must be reported as a launch error");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
    assert!(error.to_string().contains(&missing.display().to_string()));
}

#[cfg(unix)]
#[test]
fn run_vlie_check_preserves_a_child_exit_code_of_127() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("vlie");
    vlie_test_support::write_executable(&binary, "#!/bin/sh\necho 'child failed' >&2\nexit 127\n")
        .unwrap();
    let run = run_vlie_check(&binary, dir.path(), 1, None).unwrap();
    assert!(run.crashed());
    assert_eq!(run.measured.exit_code, 127);
    assert!(run.stderr.contains("child failed"));
}

#[test]
fn check_run_parsers_extract_peak_rss_relativize_split_time_and_excerpt_crashes() {
    assert_eq!(
        parse_peak_rss("Maximum resident set size (kbytes): 1024\n"),
        1024 * 1024
    );
    assert_eq!(parse_peak_rss("  4096  maximum resident set size\n"), 4096);
    assert_eq!(parse_peak_rss("no rss here\n"), 0);
    assert_eq!(
        parse_peak_rss("Maximum resident set size (kbytes): 9999999999999999999999\n"),
        0
    );
    assert_eq!(relativize(r"/p/a/b/C.java", Path::new("/p")), "a/b/C.java");
    assert_eq!(relativize(r"/p\a\C.java", Path::new("/p")), r"a\C.java");

    let (tool, time) =
        split_time_report("child err\n\tCommand being timed: \"vlie\"\n\tUser time: 1.0\n");
    assert_eq!(tool, "child err\n");
    assert!(time.contains("Command being timed:"));

    let (tool, time) = split_time_report(
        "child err\nCommand exited with non-zero status 1\n\tCommand being timed: \"vlie\"\n",
    );
    assert_eq!(tool, "child err\n");
    assert!(time.contains("Command exited"));

    let (tool, time) = split_time_report(
        "warn\n        0.10 real         0.05 user\n   1024  maximum resident set size\n",
    );
    assert_eq!(tool, "warn\n");
    assert!(time.contains("maximum resident set size"));

    let (tool, time) = split_time_report("plain error\n");
    assert_eq!(tool, "plain error\n");
    assert_eq!(time, "");

    assert_eq!(crash_excerpt("  \n\t\n"), None);
    let many_lines: String = (0..30).map(|i| format!("line-{i}\n")).collect();
    let tail = crash_excerpt(&many_lines).unwrap();
    assert!(!tail.contains("line-0\n"));
    assert!(tail.contains("line-29"));
    let panic_log = "before\nthread 'main' panicked at foo.rs:1\nframe 1\n";
    let excerpt = crash_excerpt(panic_log).unwrap();
    assert!(!excerpt.contains("before"));
    assert!(excerpt.contains("panicked at"));
}

#[test]
fn artifact_and_baseline_format_severities_exclusions_endings_and_compare_ties() {
    let sev = SeverityCounts {
        error: 2,
        warning: 3,
        information: 4,
        hint: 5,
    };
    assert_eq!(
        sev.to_string(),
        "2 error(s), 3 warning(s), 4 information, 5 hint(s)"
    );
    assert!(
        ExclusionReport {
            prefix: "gen".into(),
            reason: "auto".into(),
            count: 0,
        }
        .to_string()
        .contains("matched no diagnostics")
    );
    assert!(
        ExclusionReport {
            prefix: "gen".into(),
            reason: "auto".into(),
            count: 3,
        }
        .to_string()
        .contains("excluded 3 diagnostic(s)")
    );

    let mut a = sample_artifact("p");
    a.crashed = true;
    a.signal = Some(15);
    let (mut o, mut e) = (String::new(), String::new());
    render_delta(&mut o, &mut e, &a, None, None);
    assert!(o.contains("killed by signal 15"), "{o}");
    a.signal = None;
    a.exit_code = Some(42);
    o.clear();
    render_delta(&mut o, &mut e, &a, None, None);
    assert!(o.contains("exited with code 42"), "{o}");
    a.exit_code = None;
    o.clear();
    render_delta(&mut o, &mut e, &a, None, None);
    assert!(o.contains("gave no usable result"), "{o}");

    let dir = tempfile::tempdir().unwrap();
    assert!(RunArtifact::previous(dir.path()).is_none());
    let art_dir = dir.path().join("tests/.cache/check-corpus/.artifacts");
    fs::create_dir_all(&art_dir).unwrap();
    fs::write(art_dir.join("latest.json"), "{bad").unwrap();
    assert!(RunArtifact::previous(dir.path()).is_none());
    assert_eq!(current_commit(dir.path()), "unknown");

    let bpath = dir.path().join("sub/base.json");
    let base = Baseline {
        excluded_paths: vec![],
        entries: vec![entry("J01001", "A.java", 1)],
        environment: None,
    };
    write_baseline(&bpath, &base).unwrap();
    assert_eq!(
        load_existing_baseline(&bpath)
            .unwrap()
            .unwrap()
            .entries
            .len(),
        1
    );
    let diff = compare(&[diag("J01002", "A.java", 1)], &base);
    assert_eq!(diff.added.len(), 1);
    assert_eq!(diff.fixed.len(), 1);

    let env_a = Environment {
        version: VERSION,
        machine: "m1".into(),
        toolchain: "linux-aarch64-jdk21".into(),
    };
    assert!(env_a.to_string().contains("m1"));
    assert!(Provenance::Same.is_comparable());
    assert!(Provenance::Same.staleness().is_none());
    assert!(!Provenance::Unknown("u".into()).is_comparable());
    assert!(Provenance::Unknown("u".into()).staleness().is_some());
    assert!(!Provenance::Different("diff".into()).is_comparable());
    let id_file = dir.path().join("id/machine-id");
    let id1 = persisted_machine_id(&id_file).unwrap();
    let id2 = persisted_machine_id(&id_file).unwrap();
    assert_eq!(id1, id2);

    let mut records = Vec::new();
    for i in 0..7 {
        records.push(diag("J06001", &format!("F{i}.java"), 1));
    }
    records.push(diag("X", "Short.java", 1));
    let sum = Stats::of(&records);
    assert_eq!(sum.top_files.len(), 5);
    assert_eq!(sum.unresolved_per_kloc(0), 0.0);
    assert!(sum.unresolved_per_kloc(1000) > 0.0);
    let now = BTreeMap::from([("J00001".into(), 2), ("J00002".into(), 2)]);
    let prev = BTreeMap::from([("J00001".into(), 1), ("J00002".into(), 1)]);
    let deltas = code_deltas(&now, &prev);
    assert_eq!(deltas[0].0, "J00001");
    assert_eq!(deltas[1].0, "J00002");
}

#[test]
fn run_report_merges_fixed_nobaseline_and_crashed_artifacts_with_run_url() {
    let dir = tempfile::tempdir().unwrap();
    let arts_dir = dir.path().join("arts");
    fs::create_dir(&arts_dir).unwrap();
    let a1_path = arts_dir.join("run1.json");
    let catalog: Vec<_> = vlie_real_project_corpus::projects::all().take(3).collect();
    let (n_fixed, n_nobase, n_crash) = (catalog[0].name, catalog[1].name, catalog[2].name);

    let mut p_fixed = sample_artifact(n_fixed);
    p_fixed.fixed = 2;
    p_fixed.fixed_entries = vec![entry("J01001", "a b/F.java", 1)];
    p_fixed.baseline_stale = Some("line1\nline2".into());
    p_fixed.failed_builds = vec!["b1".into()];
    p_fixed.unresolved_builds = vec!["u1".into()];

    let mut p_nobase = sample_artifact(n_nobase);
    p_nobase.has_baseline = false;
    p_nobase.counted = 1;
    p_nobase.added = 1;

    let mut p_crash = sample_artifact(n_crash);
    p_crash.crashed = true;
    p_crash.peak_rss_bytes = 2 * 1024 * 1024;
    p_crash.panic = Some("`boom`".into());

    let run_art = RunArtifact {
        commit: "0123456789abcdef".into(),
        started_unix: 1,
        harness_jobs: 2,
        duration_secs: 3.5,
        observed_codes: BTreeSet::from(["J01001".to_string()]),
        projects: vec![p_fixed, p_nobase, p_crash],
    };
    fs::write(&a1_path, serde_json::to_vec(&run_art).unwrap()).unwrap();
    let out_dir = dir.path().join("out");
    let code = run_report(&ReportArgs {
        artifacts: arts_dir,
        out: out_dir.clone(),
        projects: vec![n_fixed.into(), n_nobase.into(), n_crash.into()],
        run_url: Some("https://example.invalid/run/1".into()),
        summary_limit: 100_000,
    })
    .unwrap();
    assert_eq!(code, std::process::ExitCode::from(2));
    let md = fs::read_to_string(out_dir.join("summary.md")).unwrap();
    assert!(
        md.contains("Job logs: <https://example.invalid/run/1>"),
        "{md}"
    );
    assert!(md.contains("a%20b/F.java#L1"), "{md}");
    assert!(md.contains("mise run check-corpus-update-baseline"), "{md}");
}

#[cfg(unix)]
#[test]
fn check_corpus_run_with_crashing_stand_in_vlie_writes_artifact_and_exits_two() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("crates/tools/vlie-xtask")).unwrap();
    fs::write(
        ws.join("crates/tools/vlie-xtask/Cargo.toml"),
        "[package]\nname = \"vlie-xtask\"\n",
    )
    .unwrap();

    let project = vlie_real_project_corpus::projects::all()
        .find(|p| matches!(p.model, Model::Sync))
        .expect("at least one sync project in catalog");
    let proj_cache = ws.join("tests/.cache/check-corpus").join(project.name);
    fs::create_dir_all(proj_cache.join(".git")).unwrap();
    fs::create_dir_all(proj_cache.join(".vlie")).unwrap();
    fs::write(
        proj_cache.join(REVISION_FILE),
        format!("{}\n", project.commit),
    )
    .unwrap();
    fs::write(
        proj_cache.join(".vlie/project.json"),
        r#"{"version":4,"modules":[]}"#,
    )
    .unwrap();
    fs::write(stamp_path(&proj_cache), project_stamp(project)).unwrap();

    let stub_bin = dir.path().join("bin");
    fs::create_dir(&stub_bin).unwrap();
    vlie_test_support::write_executable(
        stub_bin.join("git"),
        "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = \"--verify\" ]; then\n    printf '%s\\n' \"$VLIE_STUB_GIT_HEAD\"\n    exit 0\n  fi\n  if [ \"$arg\" = \"--short\" ]; then\n    printf 'deadbee\\n'\n    exit 0\n  fi\ndone\necho \"unexpected git args: $*\" >&2\nexit 1\n",
    )
    .unwrap();

    let stand_in_vlie = dir.path().join("stand-in-vlie");
    vlie_test_support::write_executable(
        &stand_in_vlie,
        "#!/bin/sh\necho \"thread 'main' panicked at check.rs:1: simulated stand-in crash\" >&2\nexit 2\n",
    )
    .unwrap();

    let mut path_entries = vec![stub_bin];
    if let Some(existing) = std::env::var_os("PATH") {
        path_entries.extend(std::env::split_paths(&existing));
    }
    let path_env = std::env::join_paths(path_entries).unwrap();

    let output = Command::new(vlie_corpus_bin())
        .current_dir(&ws)
        .args([
            "check-corpus",
            "--project",
            project.name,
            "--no-cache",
            "--vlie",
        ])
        .arg(&stand_in_vlie)
        .env("PATH", path_env)
        .env("VLIE_STUB_GIT_HEAD", project.commit)
        .env("VLIE_CORPUS_MACHINE_ID", "test-machine")
        .output()
        .expect("run vlie-corpus check-corpus");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(2),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let artifacts_dir = ws.join("tests/.cache/check-corpus/.artifacts");
    let commit_artifact_path = artifacts_dir.join("deadbee.json");
    let latest_artifact_path = artifacts_dir.join("latest.json");
    assert!(
        commit_artifact_path.is_file(),
        "missing commit artifact; stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(latest_artifact_path.is_file(), "missing latest.json");

    let artifact: RunArtifact =
        serde_json::from_slice(&fs::read(&commit_artifact_path).unwrap()).unwrap();
    assert_eq!(artifact.commit, "deadbee");
    assert_eq!(artifact.projects.len(), 1);
    assert_eq!(artifact.projects[0].name, project.name);
    assert!(artifact.projects[0].crashed);
    assert_eq!(artifact.projects[0].exit_code, Some(2));
    assert!(
        artifact.projects[0]
            .panic
            .as_deref()
            .is_some_and(|p| p.contains("simulated stand-in crash")),
        "unexpected panic excerpt: {:?}",
        artifact.projects[0].panic
    );
}
