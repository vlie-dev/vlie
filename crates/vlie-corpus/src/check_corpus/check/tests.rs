// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
printf '%s\n' '{"message":"skipped","skipped_extensions":["own"]}' '{"file":"A.java","code":"J06005","severity":"error","range":{"start":{"line":0}}}'
exit 1
"#).unwrap();
    let run = run_vlie_check(&binary, dir.path(), 1, None).unwrap();
    assert_eq!(run.diagnostics.len(), 1);
    assert_eq!(run.diagnostics[0].code, "J06005");
    assert_eq!(run.exit_code, 1);
}

#[cfg(unix)]
#[test]
fn corpus_type_capture_requires_fresh_output() {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("vlie");
    let types = dir.path().join("types.json");
    vlie_test_support::write_executable(
        &binary,
        "#!/bin/sh\nprintf '[]\\n' > \"$VLIE_ORACLE_TYPE_RECORDS\"\n",
    )
    .unwrap();
    run_vlie_check(&binary, dir.path(), 1, Some(&types)).unwrap();
    assert_eq!(std::fs::read_to_string(&types).unwrap(), "[]");
    std::fs::remove_file(&types).unwrap();
    vlie_test_support::write_executable(&binary, "#!/bin/sh\nexit 0\n").unwrap();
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
    vlie_test_support::write_executable(&binary, format!("#!/bin/sh\n{script}\n")).unwrap();
    let args = CheckCorpusArgs {
        update_baseline,
        project: None,
        language: None,
        verify_determinism,
        no_cache: true,
        record_types: false,
        resync: false,
        detach: false,
        detached_child: false,
        profile: "release".to_string(),
        vlie: None,
        jobs: None,
        prepare: false,
        list: false,
    };
    let project = projects::all().next().unwrap();
    let prepared = Preparation {
        sync_error,
        environment,
        baseline,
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
    let model: vlie_project::ProjectConfig = serde_json::from_str(invalid).unwrap();
    let error = vlie_project::write_project_config(dir.path(), &model)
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
    use super::super::environment::tests::env;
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
    use super::super::environment::tests::env;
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
    use super::super::environment::tests::env;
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
    use super::super::environment::tests::env;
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
    use super::super::environment::tests::env;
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
    use super::super::environment::tests::env;
    let here = env("laptop", "jdk21");
    let project = tempfile::TempDir::new().unwrap();
    let files = tempfile::TempDir::new().unwrap();
    let name = projects::all().next().unwrap().name;
    let path = super::super::baseline::baseline_path(files.path(), name);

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
    let round_trip: artifact::ProjectArtifact = serde_json::from_value(artifact.clone()).unwrap();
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
