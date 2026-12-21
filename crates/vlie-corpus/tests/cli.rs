// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI tests for the `vlie-corpus` binary.

use std::process::Command;

mod support;

use support::vlie_corpus_bin;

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
