// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI tests for the `vlie-corpus` binary.

use std::process::Command;

use crate::support::{copy_javac_manifest, vlie_corpus_bin};

/// REQ-8871: listing a project uses the workspace cache from any cwd.
#[test]
fn check_corpus_list_uses_the_workspace_root() {
    let tmp = tempfile::tempdir().unwrap();
    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["check-corpus", "--list", "--project", "guava"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let expected = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/.cache/check-corpus/guava");
    assert!(expected.is_absolute());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        expected.to_str().unwrap()
    );
}

/// REQ-9954: `vlie-corpus corpus check` runs without a `tracing` subscriber,
/// so an invalid or out-of-range `VLIE_STACK_SIZE` still prints its fallback
/// warning once on stderr while checking files on the default stack.
#[test]
fn corpus_check_warns_once_on_invalid_stack_size_and_analyzes_files() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_java = tmp.path().join("tests/.cache/java");
    std::fs::create_dir_all(&cache_java).unwrap();
    std::fs::write(
        tmp.path().join("tests/corpus-allowlist.json"),
        r#"{"schema_version": 1, "entries": []}"#,
    )
    .unwrap();
    copy_javac_manifest(tmp.path());
    let sample = cache_java.join("Sample.java");
    std::fs::write(&sample, "class Sample { int value() { return 1; } }\n").unwrap();
    let report = tmp.path().join("report.json");

    for value in ["8", "4097", "not-a-number"] {
        let output = Command::new(vlie_corpus_bin())
            .current_dir(tmp.path())
            .args(["corpus", "check", "java/Sample.java", "--json-out"])
            .arg(&report)
            .env("VLIE_STACK_SIZE", value)
            .output()
            .expect("failed to run vlie-corpus binary");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "value={value}: stdout={stdout}\nstderr={stderr}"
        );
        assert!(
            stderr.contains("[1/1]"),
            "expected 1/1 files analyzed for value={value}, got stderr:\n{stderr}"
        );
        let needle = format!("Ignoring VLIE_STACK_SIZE={value}");
        let count = stderr.lines().filter(|line| line.contains(&needle)).count();
        assert_eq!(
            count, 1,
            "expected warning once on stderr for value={value}, got:\n{stderr}"
        );
    }
}

/// REQ-3708, REQ-6213: an allowlist entry with an empty or missing `reason`
/// propagates an error from `Allowlist::load` through `corpus::check` to
/// `fn main`, exiting nonzero without calling `std::process::exit` in a helper.
#[test]
fn corpus_check_exits_nonzero_when_allowlist_entry_has_empty_reason() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_java = tmp.path().join("tests/.cache/java");
    std::fs::create_dir_all(&cache_java).unwrap();
    std::fs::write(cache_java.join("Sample.java"), "class Sample {}\n").unwrap();
    std::fs::write(
        tmp.path().join("tests/corpus-allowlist.json"),
        r#"{
            "schema_version": 1,
            "entries": [
                {
                    "match": "java/Sample.java",
                    "suppress": ["diagnostics"],
                    "reason": "   "
                }
            ]
        }"#,
    )
    .unwrap();
    let report = tmp.path().join("report.json");

    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["corpus", "check", "java/Sample.java", "--json-out"])
        .arg(&report)
        .output()
        .expect("failed to run vlie-corpus binary");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "expected nonzero exit for empty allowlist reason, got stderr:\n{stderr}"
    );
    assert_eq!(output.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("empty `reason`"),
        "expected allowlist reason error on stderr, got:\n{stderr}"
    );
}

/// REQ-8078, REQ-8080: a parse error on a Java file the `javac` manifest
/// accepts fails `corpus check`, which prints the false-positive count.
#[test]
fn corpus_check_fails_on_a_java_false_positive() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_java = tmp.path().join("tests/.cache/java");
    std::fs::create_dir_all(&cache_java).unwrap();
    std::fs::write(
        tmp.path().join("tests/corpus-allowlist.json"),
        r#"{"schema_version": 1, "entries": []}"#,
    )
    .unwrap();
    copy_javac_manifest(tmp.path());
    std::fs::write(
        cache_java.join("Broken.java"),
        "class Broken { int y = ; }\n",
    )
    .unwrap();

    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["corpus", "check", "java/Broken.java", "--json-out"])
        .arg(tmp.path().join("report.json"))
        .output()
        .expect("failed to run vlie-corpus binary");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stdout:\n{stdout}");
    assert!(stdout.contains("javac false positives:   1"), "{stdout}");
    assert!(stdout.contains("javac false negatives:   0"), "{stdout}");
    assert!(stderr.contains("1 javac false positives"), "{stderr}");
}

/// REQ-3713: a file with only an opt-in diagnostic is reported on the opt-in
/// line and never as a diagnostic file.
#[test]
fn corpus_check_reports_opt_in_diagnostics_on_their_own_line() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_java = tmp.path().join("tests/.cache/java");
    std::fs::create_dir_all(&cache_java).unwrap();
    std::fs::write(
        tmp.path().join("tests/corpus-allowlist.json"),
        r#"{"schema_version": 1, "entries": []}"#,
    )
    .unwrap();
    copy_javac_manifest(tmp.path());
    std::fs::write(
        cache_java.join("Docs.java"),
        "/** one */ /** two */ class Docs {}\n",
    )
    .unwrap();
    let json = tmp.path().join("report.json");

    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["corpus", "check", "java/Docs.java", "--json-out"])
        .arg(&json)
        .output()
        .expect("failed to run vlie-corpus binary");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Opt-in diagnostics:"), "{stdout}");
    assert!(stdout.contains("Diagnostic files:        0"), "{stdout}");
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(report["totals"]["opt_in_diagnostic_files"], 1);
    assert_eq!(report["totals"]["diagnostic_files"], 0);
}

/// REQ-8078: a missing manifest is an error rather than an empty one, so a
/// check never passes by judging nothing.
#[test]
fn corpus_check_fails_without_the_javac_manifest() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_java = tmp.path().join("tests/.cache/java");
    std::fs::create_dir_all(&cache_java).unwrap();
    std::fs::write(
        tmp.path().join("tests/corpus-allowlist.json"),
        r#"{"schema_version": 1, "entries": []}"#,
    )
    .unwrap();
    std::fs::write(cache_java.join("Sample.java"), "class Sample {}\n").unwrap();

    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["corpus", "check", "java/Sample.java", "--json-out"])
        .arg(tmp.path().join("report.json"))
        .output()
        .expect("failed to run vlie-corpus binary");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("javac manifest"), "{stderr}");
}

/// REQ-8078: `corpus dump` without a downloaded Java corpus fails with the
/// command that fetches it, and writes no manifest.
#[test]
fn corpus_dump_fails_without_the_java_cache() {
    let tmp = tempfile::TempDir::new().unwrap();
    let out = tmp.path().join("manifest.json");

    let output = Command::new(vlie_corpus_bin())
        .current_dir(tmp.path())
        .args(["corpus", "dump", "--out"])
        .arg(&out)
        .output()
        .expect("failed to run vlie-corpus binary");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("corpus download java"), "{stderr}");
    assert!(!out.exists());
}

/// Writes a minimal `corpus-report.json` of units `a`, `b`, and `c` plus any
/// other `failing` name; the `failing` units fail round-trip and the rest pass.
fn write_report(dir: &std::path::Path, name: &str, failing: &[&str]) -> std::path::PathBuf {
    let mut names = vec!["a", "b", "c"];
    for extra in failing {
        if !names.contains(extra) {
            names.push(extra);
        }
    }
    let units: Vec<String> = names
        .iter()
        .map(|n| {
            let failure = if failing.contains(n) {
                r#""x""#
            } else {
                "null"
            };
            format!(r#"{{"name":"{n}","roundtrip_failure":{failure},"structural_failures":[]}}"#)
        })
        .collect();
    let path = dir.join(name);
    std::fs::write(
        &path,
        format!(
            r#"{{"schema_version":4,"totals":{{"read_errors":0,"panics":0,"failed_units":{},"hir_unexpected_missing":0,"hir_arena_violations":0}},"projects":[{{"path":"java/P.java","units":[{}],"unit_panics":[],"hir_panics":[],"hir_unexpected_missing":0,"hir_arena_violations":0,"skipped_reason":null}}]}}"#,
            failing.len(),
            units.join(",")
        ),
    )
    .expect("failed to write the report fixture");
    path
}

fn compare(baseline: &std::path::Path, candidate: &std::path::Path) -> std::process::Output {
    Command::new(vlie_corpus_bin())
        .args(["corpus", "compare"])
        .arg(baseline)
        .arg(candidate)
        .output()
        .expect("failed to run vlie-corpus binary")
}

/// REQ-7918: `vlie-corpus corpus compare` prints the net delta and exits zero
/// for a net reduction.
#[test]
fn corpus_compare_passes_a_net_reduction_and_prints_the_delta() {
    let tmp = tempfile::TempDir::new().unwrap();
    let baseline = write_report(tmp.path(), "base.json", &["a", "b"]);
    let better = write_report(tmp.path(), "better.json", &["a"]);
    let output = compare(&baseline, &better);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("mismatches: 2 -> 1 (net -1)"));
}

/// REQ-7918: a newly failing unit, an equal nonzero count, and a baseline
/// failure missing from the candidate each fail the command.
#[test]
fn corpus_compare_fails_without_a_clean_reduction() {
    let tmp = tempfile::TempDir::new().unwrap();
    let baseline = write_report(tmp.path(), "base.json", &["a", "b"]);
    let swapped = write_report(tmp.path(), "swapped.json", &["c"]);
    let output = compare(&baseline, &swapped);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("java/P.java :: c"));

    let one = write_report(tmp.path(), "one.json", &["a"]);
    assert!(!compare(&one, &one).status.success());
}

/// REQ-7918: reports without any mismatch have nothing to reduce and pass.
#[test]
fn corpus_compare_passes_two_clean_reports() {
    let tmp = tempfile::TempDir::new().unwrap();
    let clean = write_report(tmp.path(), "clean.json", &[]);
    assert!(compare(&clean, &clean).status.success());
}

/// REQ-7918: a file that is not a corpus report is an error, never a clean report.
#[test]
fn corpus_compare_rejects_unreadable_and_malformed_reports() {
    let tmp = tempfile::TempDir::new().unwrap();
    let baseline = write_report(tmp.path(), "base.json", &["a"]);
    let empty = tmp.path().join("empty.json");
    std::fs::write(&empty, "{}").unwrap();
    assert!(!compare(&baseline, &empty).status.success());
    assert!(
        !compare(&baseline, &tmp.path().join("missing.json"))
            .status
            .success()
    );
}

#[test]
fn detached_child_records_error_at_entry_point() {
    let output = Command::new(vlie_corpus_bin())
        .args([
            "check-corpus",
            "--detached-child",
            "--project",
            "no-such-project",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("no corpus project"), "{stderr}");
    assert_eq!(stderr.lines().last(), Some("check-corpus exit: 1"));
}

/// A project of another language than the one asked for exists, and the error
/// says which corpus holds it.
#[test]
fn check_corpus_names_the_language_of_a_project_the_filter_left_out() {
    let output = Command::new(vlie_corpus_bin())
        .args(["check-corpus", "--list", "--project", "guava"])
        .args(["--language", "kotlin"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("guava is a java project"), "{stderr}");
}

/// A determinism check writes no baseline, so asking for both is a usage
/// error and not an update that silently never happened.
#[test]
fn check_corpus_refuses_an_update_with_a_determinism_check() {
    let output = Command::new(vlie_corpus_bin())
        .args(["check-corpus", "--project", "no-such-project"])
        .args(["--update-baseline", "--verify-determinism"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
}
