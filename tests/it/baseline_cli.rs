// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Output;

use serde_json::Value;

use crate::smoke::{Watch, configured_java_project};

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

/// REQ-3221: a recorded occurrence survives line shifts and checkout changes,
/// while an additional occurrence and a different finding still fail the check.
#[test]
fn baseline_suppresses_recorded_occurrences_across_checkouts() {
    for (name, initial, duplicate, different) in [
        (
            "A.java",
            "class A { int x = \"s\"; }\n",
            "class A { int x = \"s\";\n int y = \"s\"; }\n",
            "class A { int x = \"s\"; boolean z = 1; }\n",
        ),
        (
            "B.kt",
            "val x: Int = \"s\"\n",
            "val x: Int = \"s\"\nval y: Int = \"s\"\n",
            "val x: Int = \"s\"\nval z: Boolean = 1\n",
        ),
    ] {
        let original = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let baseline = original.path().join("baseline.jsonl");
        std::fs::write(original.path().join(name), initial).unwrap();
        let check = |root: &Path, baseline: Option<&Path>| {
            let mut command = crate::vlie_command();
            command.current_dir(root).args([
                "check",
                "--no-sync",
                "--file",
                name,
                "--format",
                "json",
                "--limit",
                "0",
                "--fail-on",
                "error",
            ]);
            if let Some(baseline) = baseline {
                command.arg("--baseline").arg(baseline);
            }
            command.output().unwrap()
        };
        let recorded = check(original.path(), None);
        assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
        let items = json_lines(&recorded);
        assert!(
            items.iter().any(|item| item["code"] == "J33061"),
            "{items:?}"
        );
        let errors: Vec<_> = items
            .iter()
            .filter(|item| item["severity"] == "error")
            .collect();
        assert_eq!(errors.len(), 1, "{recorded:?}");
        assert_eq!(errors[0]["file"], name);
        std::fs::write(&baseline, &recorded.stdout).unwrap();
        std::fs::write(checkout.path().join(name), format!("\n\n{initial}")).unwrap();
        let clean = check(checkout.path(), Some(&baseline));
        assert_eq!(clean.status.code(), Some(0), "{clean:?}");
        assert!(clean.stdout.is_empty(), "{clean:?}");
        std::fs::write(checkout.path().join(name), format!("\n\n{duplicate}")).unwrap();
        let added = check(checkout.path(), Some(&baseline));
        assert_eq!(added.status.code(), Some(1), "{added:?}");
        let added = json_lines(&added);
        assert_eq!(added.len(), 1, "{added:?}");
        assert_eq!(added[0]["code"], errors[0]["code"]);
        assert_eq!(added[0]["message"], errors[0]["message"]);
        assert_eq!(added[0]["range"]["start"]["line"], 3);
        std::fs::write(checkout.path().join(name), different).unwrap();
        let novel = check(checkout.path(), Some(&baseline));
        assert_eq!(novel.status.code(), Some(1), "{novel:?}");
        let novel = json_lines(&novel);
        assert_eq!(novel.len(), 1, "{novel:?}");
        assert_ne!(novel[0]["message"], errors[0]["message"]);
    }
}

/// REQ-3221: a corrupt or missing report fails even when analysis is clean.
#[test]
fn baseline_errors_exit_two() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("A.java"), "class A {}\n").unwrap();
    std::fs::write(dir.path().join("bad.jsonl"), "{}\n").unwrap();
    for name in ["bad.jsonl", "missing.jsonl"] {
        let output = crate::vlie_command()
            .current_dir(dir.path())
            .args(["check", "--no-sync", "--all", "--baseline", name])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("baseline") && error.contains(name),
            "{error}"
        );
        if name == "bad.jsonl" {
            assert!(
                error.contains("line 1") && error.contains("missing field"),
                "{error}"
            );
        }
    }
}

/// REQ-3221: deployment context does not invalidate a recorded finding.
#[test]
fn baseline_carries_configuration_and_captured_findings_across_checkouts() {
    let original = tempfile::tempdir().unwrap();
    let checkout = tempfile::tempdir().unwrap();
    let record_capture = |root: &Path, time: &str, message: &str| {
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        let captured = serde_json::json!({
            "version": 1,
            "synced_at": time,
            "compilations": [{"diagnostics": [{
                "key": "compiler.err.proc.messager",
                "kind": "ERROR",
                "message": message,
                "processor": "example.Processor"
            }]}]
        });
        std::fs::write(root.join(".vlie/captured.json"), captured.to_string()).unwrap();
    };
    for (root, time) in [
        (original.path(), "2026-12-01T00:00:00Z"),
        (checkout.path(), "2026-12-02T00:00:00Z"),
    ] {
        std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
        record_capture(root, time, "processor finding");
    }
    let check = |root: &Path, baseline: Option<&Path>| {
        let mut command = crate::vlie_command();
        command.current_dir(root).args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
            "--fail-on",
            "warning",
        ]);
        if let Some(baseline) = baseline {
            command.arg("--baseline").arg(baseline);
        }
        command.output().unwrap()
    };
    let recorded = check(original.path(), None);
    assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
    let items = json_lines(&recorded);
    assert!(
        items.iter().any(|d| d["code"] == "J33061"
            && d["message"]
                .as_str()
                .unwrap()
                .contains("affected file count 1")),
        "{items:?}"
    );
    assert!(
        items.iter().any(|d| d["code"] == "J33025"
            && d["message"]
                .as_str()
                .unwrap()
                .contains("2026-12-01T00:00:00Z")),
        "{items:?}"
    );
    let baseline = original.path().join("baseline.jsonl");
    std::fs::write(&baseline, &recorded.stdout).unwrap();
    let copied = check(checkout.path(), Some(&baseline));
    assert_eq!(copied.status.code(), Some(0), "{copied:?}");
    assert!(copied.stdout.is_empty(), "{copied:?}");

    std::fs::write(checkout.path().join("B.java"), "class B {}\n").unwrap();
    let changed = check(checkout.path(), Some(&baseline));
    assert_eq!(changed.status.code(), Some(0), "{changed:?}");
    assert!(changed.stdout.is_empty(), "{changed:?}");
    record_capture(
        checkout.path(),
        "2026-12-03T00:00:00Z",
        "new processor finding",
    );
    let novel = check(checkout.path(), Some(&baseline));
    assert_eq!(novel.status.code(), Some(1), "{novel:?}");
    let novel = json_lines(&novel);
    assert_eq!(novel.len(), 1, "{novel:?}");
    assert_eq!(novel[0]["code"], "J33025");
    assert!(
        novel[0]["message"]
            .as_str()
            .unwrap()
            .contains("new processor finding")
    );
}

fn record_baseline(root: &Path) -> std::path::PathBuf {
    let output = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let baseline = root.join("baseline.jsonl");
    std::fs::write(&baseline, output.stdout).unwrap();
    baseline
}

/// REQ-3221: each watch batch uses the baseline's original counts.
#[test]
fn baseline_watch_restores_counts_for_each_report() {
    let tmp = configured_java_project();
    let root = tmp.path();
    let source = root.join("A.java");
    let initial = "class A { int x = \"s\"; }\n";
    std::fs::write(&source, initial).unwrap();
    let baseline = record_baseline(root);
    let watch = Watch::start_format(
        root,
        "gitlab",
        &[
            "--all",
            "--no-sync",
            "--baseline",
            baseline.to_str().unwrap(),
        ],
    );
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
    std::fs::write(&source, "class A { int x = \"s\"; int y = \"s\"; }\n").unwrap();
    let batch = watch.next().expect("the duplicate batch");
    assert_eq!(batch.as_array().unwrap().len(), 1, "{batch}");
    assert_eq!(batch[0]["check_name"], "J08001");
    std::fs::write(&source, initial).unwrap();
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
}

/// REQ-3221: safe fixes run, then the remaining recorded findings are suppressed.
#[test]
fn baseline_fix_suppresses_remaining_error_after_applying_safe_fix() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Helper.java"),
        "package p; public class Helper {}\n",
    )
    .unwrap();
    let source = root.join("Mixed.java");
    let body = "class Mixed { Helper h; int bad = \"not an int\"; }\n";
    std::fs::write(&source, format!("import p.Helper;\n{body}")).unwrap();
    let baseline = record_baseline(root);
    std::fs::write(&source, body).unwrap();
    let output = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--fix",
            "--allow-dirty",
            "--format",
            "json",
            "--baseline",
        ])
        .arg(baseline)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        std::fs::read_to_string(source)
            .unwrap()
            .contains("import p.Helper;")
    );
}
