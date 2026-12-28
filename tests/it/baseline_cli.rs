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

/// REQ-1269: `[lint].baseline` in `.vlie.toml` is resolved relative to the
/// `.vlie.toml` directory, hides recorded findings, and reports new ones for
/// both Java and Kotlin.
#[test]
fn configured_baseline_hides_recorded_and_reports_new() {
    for (name, initial, with_new) in [
        (
            "A.java",
            "class A { int x = \"s\"; }\n",
            "class A { int x = \"s\"; boolean z = 1; }\n",
        ),
        (
            "B.kt",
            "val x: Int = \"s\"\n",
            "val x: Int = \"s\"\nval z: Boolean = 1\n",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join(name), initial).unwrap();
        let recorded = crate::vlie_command()
            .current_dir(root)
            .args([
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
            ])
            .output()
            .unwrap();
        assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
        std::fs::create_dir_all(root.join("baselines")).unwrap();
        std::fs::write(root.join("baselines/vlie.jsonl"), &recorded.stdout).unwrap();
        std::fs::write(
            root.join(".vlie.toml"),
            "[lint]\nbaseline = \"baselines/vlie.jsonl\"\n",
        )
        .unwrap();

        let clean = crate::vlie_command()
            .current_dir(root)
            .args([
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
            ])
            .output()
            .unwrap();
        assert_eq!(clean.status.code(), Some(0), "{clean:?}");
        assert!(clean.stdout.is_empty(), "{clean:?}");

        std::fs::write(root.join(name), with_new).unwrap();
        let novel = crate::vlie_command()
            .current_dir(root)
            .args([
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
            ])
            .output()
            .unwrap();
        assert_eq!(novel.status.code(), Some(1), "{novel:?}");
        let items = json_lines(&novel);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0]["file"], name);
    }
}

/// REQ-1269: `--baseline <FILE>` overrides `[lint].baseline`, even when the
/// configured baseline points to a missing file.
#[test]
fn cli_baseline_overrides_configured_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("A.java"), "class A { int x = \"s\"; }\n").unwrap();
    let recorded = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--file",
            "A.java",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
    let override_path = root.join("override.jsonl");
    std::fs::write(&override_path, &recorded.stdout).unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"does-not-exist.jsonl\"\n",
    )
    .unwrap();

    let clean = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--file",
            "A.java",
            "--format",
            "json",
            "--limit",
            "0",
            "--baseline",
        ])
        .arg(&override_path)
        .output()
        .unwrap();
    assert_eq!(clean.status.code(), Some(0), "{clean:?}");
    assert!(clean.stdout.is_empty(), "{clean:?}");
}

/// REQ-1269: a missing or malformed `[lint].baseline` exits 2 with a clear
/// error message rather than being silently ignored.
#[test]
fn configured_baseline_errors_exit_two() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(root.join("bad.jsonl"), "{}\n").unwrap();
    for name in ["bad.jsonl", "missing.jsonl"] {
        std::fs::write(
            root.join(".vlie.toml"),
            format!("[lint]\nbaseline = \"{name}\"\n"),
        )
        .unwrap();
        let output = crate::vlie_command()
            .current_dir(root)
            .args(["check", "--no-sync", "--all"])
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

/// REQ-1269: `vlie check --watch` honors `[lint].baseline` without `--baseline`.
#[test]
fn configured_baseline_applies_in_watch_mode() {
    let tmp = configured_java_project();
    let root = tmp.path();
    let source = root.join("A.java");
    let initial = "class A { int x = \"s\"; }\n";
    std::fs::write(&source, initial).unwrap();
    let _baseline = record_baseline(root);
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();
    let watch = Watch::start_format(root, "gitlab", &["--all", "--no-sync"]);
    assert_eq!(watch.next().unwrap(), serde_json::json!([]));
    std::fs::write(&source, "class A { int x = \"s\"; int y = \"s\"; }\n").unwrap();
    let batch = watch.next().expect("the duplicate batch");
    assert_eq!(batch.as_array().unwrap().len(), 1, "{batch}");
    assert_eq!(batch[0]["check_name"], "J08001");
}

/// REQ-1269: `--config <PATH>` and ancestor `.vlie.toml` resolve
/// `[lint].baseline` relative to the `.vlie.toml` directory, and `--fix`
/// suppresses remaining recorded findings under `[lint].baseline`.
#[test]
fn configured_baseline_resolves_explicit_config_ancestor_and_fix() {
    // 1. Explicit --config in a sibling directory resolves baseline relative to that config dir.
    let workspace = tempfile::tempdir().unwrap();
    let project = workspace.path().join("project");
    let config_dir = workspace.path().join("ci-config");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(project.join("A.java"), "class A { int x = \"s\"; }\n").unwrap();
    let recorded = crate::vlie_command()
        .current_dir(&project)
        .args([
            "check",
            "--no-sync",
            "--file",
            "A.java",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(recorded.status.code(), Some(1), "{recorded:?}");
    std::fs::write(config_dir.join("base.jsonl"), &recorded.stdout).unwrap();
    let explicit_config = config_dir.join(".vlie.toml");
    std::fs::write(&explicit_config, "[lint]\nbaseline = \"base.jsonl\"\n").unwrap();
    let explicit_clean = crate::vlie_command()
        .current_dir(&project)
        .args([
            "check",
            "--no-sync",
            "--file",
            "A.java",
            "--format",
            "json",
            "--limit",
            "0",
            "--config",
        ])
        .arg(&explicit_config)
        .output()
        .unwrap();
    assert_eq!(explicit_clean.status.code(), Some(0), "{explicit_clean:?}");
    assert!(explicit_clean.stdout.is_empty(), "{explicit_clean:?}");

    // 2. Ancestor `.vlie.toml` resolves baseline relative to the ancestor directory.
    let sub = project.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("A.java"), "class A { int x = \"s\"; }\n").unwrap();
    std::fs::write(project.join("ancestor-base.jsonl"), &recorded.stdout).unwrap();
    std::fs::write(
        project.join(".vlie.toml"),
        "[lint]\nbaseline = \"ancestor-base.jsonl\"\n",
    )
    .unwrap();
    let ancestor_clean = crate::vlie_command()
        .current_dir(&sub)
        .args([
            "check",
            "--no-sync",
            "--file",
            "A.java",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(ancestor_clean.status.code(), Some(0), "{ancestor_clean:?}");
    assert!(ancestor_clean.stdout.is_empty(), "{ancestor_clean:?}");

    // 3. Configured `[lint].baseline` applies after `--fix` without `--baseline`.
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
    let _baseline = record_baseline(root);
    std::fs::write(&source, body).unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();
    let fixed = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--fix",
            "--allow-dirty",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(fixed.status.code(), Some(0), "{fixed:?}");
    assert!(fixed.stdout.is_empty(), "{fixed:?}");
}

/// REQ-1269: configured `[lint].baseline` and `--baseline` override apply
/// consistently on `--base`, `--overlay`, and `--stdin`.
#[test]
fn configured_and_override_baseline_apply_on_git_ref_overlay_and_stdin() {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let tmp = configured_java_project();
    let root = tmp.path();
    let config_home = tempfile::tempdir().unwrap();
    std::fs::write(root.join("A.java"), "class A { int x = \"s\"; }\n").unwrap();
    let recorded = record_baseline(root);
    let override_path = root.join("override.jsonl");
    std::fs::copy(&recorded, &override_path).unwrap();

    // 1. --overlay with configured baseline, broken-config override, and missing-config error.
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();
    let proposed = config_home.path().join("proposed.java");
    std::fs::write(&proposed, "\nclass A { int x = \"s\"; }\n").unwrap();
    let overlay_arg = format!("A.java={}", proposed.display());
    let overlay_clean = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
            "--overlay",
            &overlay_arg,
        ])
        .output()
        .unwrap();
    assert_eq!(overlay_clean.status.code(), Some(0), "{overlay_clean:?}");
    let overlay_items = json_lines(&overlay_clean);
    assert!(
        overlay_items.iter().all(|item| item.get("code").is_none()),
        "expected only metadata lines on suppressed overlay check: {overlay_items:?}"
    );

    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"missing.jsonl\"\n",
    )
    .unwrap();
    let overlay_err = crate::vlie_command()
        .current_dir(root)
        .args(["check", "--no-sync", "--overlay", &overlay_arg])
        .output()
        .unwrap();
    assert_eq!(overlay_err.status.code(), Some(2), "{overlay_err:?}");
    let overlay_override = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
            "--overlay",
            &overlay_arg,
            "--baseline",
        ])
        .arg(&override_path)
        .output()
        .unwrap();
    assert_eq!(
        overlay_override.status.code(),
        Some(0),
        "{overlay_override:?}"
    );

    // 2. --stdin with --baseline overriding a broken configured baseline.
    let stdin_baseline = root.join("stdin-base.jsonl");
    let mut probe_stdin = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--stdin",
            "--language",
            "java",
            "--format",
            "json",
            "--limit",
            "0",
            "--baseline",
        ])
        .arg(&override_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    probe_stdin
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"class S { int x = \"s\"; }\n")
        .unwrap();
    let probe_out = probe_stdin.wait_with_output().unwrap();
    assert_eq!(probe_out.status.code(), Some(1), "{probe_out:?}");
    std::fs::write(&stdin_baseline, &probe_out.stdout).unwrap();
    let mut stdin_clean = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--stdin",
            "--language",
            "java",
            "--format",
            "json",
            "--limit",
            "0",
            "--baseline",
        ])
        .arg(&stdin_baseline)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    stdin_clean
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"class S { int x = \"s\"; }\n")
        .unwrap();
    let stdin_out = stdin_clean.wait_with_output().unwrap();
    assert_eq!(stdin_out.status.code(), Some(0), "{stdin_out:?}");
    assert!(stdin_out.stdout.is_empty(), "{stdin_out:?}");

    // 3. --base <REF> with configured baseline, missing-config error, and --baseline override.
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"baseline.jsonl\"\n",
    )
    .unwrap();
    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    };
    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "commit.gpgsign", "false"]);
    run_git(&["add", "-A"]);
    run_git(&["commit", "-m", "initial"]);
    let trust = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["trust", "--grant", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(trust.status.success(), "{trust:?}");

    let base_clean = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--no-sync",
            "--base",
            "HEAD",
            "--format",
            "json",
            "--limit",
            "0",
        ])
        .output()
        .unwrap();
    assert_eq!(base_clean.status.code(), Some(0), "{base_clean:?}");
    assert!(base_clean.stdout.is_empty(), "{base_clean:?}");

    std::fs::write(
        root.join(".vlie.toml"),
        "[lint]\nbaseline = \"missing.jsonl\"\n",
    )
    .unwrap();
    run_git(&["add", ".vlie.toml"]);
    run_git(&["commit", "-m", "broken baseline"]);
    let base_err = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--no-sync", "--base", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(base_err.status.code(), Some(2), "{base_err:?}");

    let base_override = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--no-sync",
            "--base",
            "HEAD",
            "--format",
            "json",
            "--limit",
            "0",
            "--baseline",
        ])
        .arg(&override_path)
        .output()
        .unwrap();
    assert_eq!(base_override.status.code(), Some(0), "{base_override:?}");
    assert!(base_override.stdout.is_empty(), "{base_override:?}");
}
