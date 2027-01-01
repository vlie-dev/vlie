// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Preview, apply, and refusal behavior for CLI transforms.

use super::*;

#[test]
fn transform_previews_and_applies_java_and_kotlin_together() {
    let config = tempfile::tempdir().unwrap();
    let platform = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let java =
        include_str!("../../../../../fixtures/transforms/replace-deprecated-call/p/Clock.java");
    let kotlin =
        include_str!("../../../../../fixtures/transforms/replace-deprecated-call/p/Use.kt");
    write(path, "p/Clock.java", java);
    write(path, "p/Use.kt", kotlin);
    write(
        path,
        ".vlie/project.json",
        &serde_json::json!({"version": 2, "model_features": vlie_sync_dispatch::MODEL_FEATURES, "build_files": {},"modules":[{"id":":app","path":".","source_roots":[{"path":"p","kind":"source","language":"java"}],"dependencies":[]}]}).to_string(),
    );
    let run = |args: &[&str]| {
        vlie_on(platform.path(), config.path())
            .current_dir(path)
            .args(args)
            .output()
            .unwrap()
    };
    let target = [
        "run",
        "replace-deprecated-call",
        "--no-sync",
        "--arg",
        "target=p.Clock#oldNow",
    ];
    let args = [&target[..], &["--arg", "replacement=now"]].concat();
    let missing = run(&target);
    assert_eq!(missing.status.code(), Some(2), "{}", stderr(&missing));
    let absent = run(&[
        "run",
        "replace-deprecated-call",
        "--no-sync",
        "--arg",
        "target=p.DoesNotExist#oldNow",
        "--arg",
        "replacement=now",
        "--apply",
        "--allow-dirty",
    ]);
    assert_eq!(absent.status.code(), Some(3), "{}", stderr(&absent));
    assert_eq!(fs::read_to_string(path.join("p/Clock.java")).unwrap(), java);
    assert_eq!(fs::read_to_string(path.join("p/Use.kt")).unwrap(), kotlin);
    let preview = run(&args);
    assert!(preview.status.success(), "{}", stderr(&preview));
    let diff = String::from_utf8(preview.stdout).unwrap();
    assert!(
        diff.contains("Clock.java") && diff.contains("Use.kt"),
        "{diff}"
    );
    assert_eq!(fs::read_to_string(path.join("p/Clock.java")).unwrap(), java);
    assert_eq!(fs::read_to_string(path.join("p/Use.kt")).unwrap(), kotlin);
    let explicit = run(&[&args[..], &["--mode", "read-only"]].concat());
    assert!(explicit.status.success(), "{}", stderr(&explicit));
    assert_eq!(explicit.stdout, diff.as_bytes());
    let saved = run(&[&args[..], &["--diff", "preview.diff"]].concat());
    assert!(saved.status.success(), "{}", stderr(&saved));
    assert!(saved.stdout.is_empty());
    assert_eq!(fs::read_to_string(path.join("preview.diff")).unwrap(), diff);
    let refused = run(&[&args[..], &["--apply"]].concat());
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("--allow-dirty"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fs::read_to_string(path.join("p/Clock.java")).unwrap(), java);
    assert_eq!(fs::read_to_string(path.join("p/Use.kt")).unwrap(), kotlin);
    let invalid = run(&[
        &target[..],
        &["--apply", "--allow-dirty", "--arg", "replacement=missing"],
    ]
    .concat());
    assert_eq!(invalid.status.code(), Some(2), "{}", stderr(&invalid));
    assert!(
        stderr(&invalid).contains("error-level diagnostics"),
        "{}",
        stderr(&invalid)
    );
    assert_eq!(fs::read_to_string(path.join("p/Clock.java")).unwrap(), java);
    assert_eq!(fs::read_to_string(path.join("p/Use.kt")).unwrap(), kotlin);
    let applied = run(&[&args[..], &["--apply", "--allow-dirty"]].concat());
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        fs::read_to_string(path.join("p/Clock.java")).unwrap(),
        java.replace("return Clock.oldNow();", "return Clock.now();")
    );
    assert_eq!(
        fs::read_to_string(path.join("p/Use.kt")).unwrap(),
        kotlin.replace("Clock.oldNow()", "Clock.now()")
    );
    let checked = run(&["check", "--no-sync"]);
    assert!(checked.status.success(), "{}", stderr(&checked));
}

#[test]
fn transform_refuses_library_edits_and_preserves_other_sources() {
    let config = tempfile::tempdir().unwrap();
    let platform = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let source = "class A { int value() { return 1; } }\n";
    write(root.path(), "A.java", source);
    write(
        config.path(),
        "library.star",
        "ctx.edits.rename(ctx.find('A#value').items[0], 'changed')\nctx.edits.rename(ctx.find('java.lang.Object').items[0], 'Other')\nctx.edits",
    );
    let output = vlie_on(platform.path(), config.path())
        .current_dir(root.path())
        .args([
            "run",
            config.path().join("library.star").to_str().unwrap(),
            "--apply",
            "--allow-dirty",
            "--no-sync",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("library declaration"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        source
    );
}

#[test]
fn transform_large_diff_requires_a_file_and_leaves_source_untouched() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let source = "class A {}\n";
    write(root.path(), "A.java", source);
    write(
        config.path(),
        "large.star",
        "ctx.edits.replace(ctx.find('A').items[0].location, '/*' + 'x' * 61000 + '*/A')\nctx.edits",
    );
    let script_path = config.path().join("large.star");
    let args = ["run", script_path.to_str().unwrap(), "--no-sync"];
    let output = run(config.path(), root.path(), &args);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(output.stdout.is_empty());
    assert!(
        stderr(&output).contains("--diff FILE"),
        "{}",
        stderr(&output)
    );
    let saved = run(
        config.path(),
        root.path(),
        &[&args[..], &["--diff", "preview.patch"]].concat(),
    );
    assert!(saved.status.success(), "{}", stderr(&saved));
    assert!(saved.stdout.is_empty());
    assert!(
        fs::read_to_string(root.path().join("preview.patch"))
            .unwrap()
            .contains(&"x".repeat(61000))
    );
    let collision = run(
        config.path(),
        root.path(),
        &[&args[..], &["--diff", "A.java"]].concat(),
    );
    assert_eq!(collision.status.code(), Some(2), "{}", stderr(&collision));
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        source
    );
}

#[test]
fn transform_daemon_uses_the_callers_diff_path_and_apply_flags() {
    let home = crate::daemon::Home::new();
    let scripts = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let caller = tempfile::tempdir().unwrap();
    write(root.path(), "A.java", "class A {}\n");
    write(
        scripts.path(),
        "rename.star",
        "ctx.edits.rename(ctx.find('A').items[0], 'B')\nctx.edits",
    );
    let script_path = scripts.path().join("rename.star");
    let run = |extra: &[&str]| {
        home.vlie()
            .current_dir(caller.path())
            .args([
                "run",
                script_path.to_str().unwrap(),
                "--root",
                root.path().to_str().unwrap(),
                "--no-sync",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let preview = run(&["--diff", "preview.patch"]);
    assert!(preview.status.success(), "{}", stderr(&preview));
    assert!(preview.stdout.is_empty());
    assert!(
        fs::read_to_string(caller.path().join("preview.patch"))
            .unwrap()
            .contains("class B")
    );
    assert!(!root.path().join("preview.patch").exists());
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        "class A {}\n"
    );
    let destination = root.path().join("B.java");
    let collision = run(&["--diff", destination.to_str().unwrap()]);
    assert_eq!(collision.status.code(), Some(2), "{}", stderr(&collision));
    assert!(
        stderr(&collision).contains("is a source file"),
        "{}",
        stderr(&collision)
    );
    assert!(!destination.exists());
    let applied = run(&["--apply", "--allow-dirty"]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        fs::read_to_string(root.path().join("B.java")).unwrap(),
        "class B {}\n"
    );
    assert!(!root.path().join("A.java").exists());
}

#[test]
fn transform_refuses_extra_passes_ordinary_results_and_conflicting_flags() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let original = "class A {}\n";
    write(root.path(), "A.java", original);
    write(
        config.path(),
        "another.star",
        "ctx.edits.rename(ctx.find('A').items[0], 'B')\nctx.edits.next_pass()\nctx.edits",
    );
    write(config.path(), "ordinary.star", "42");
    let another = config.path().join("another.star");
    let ordinary = config.path().join("ordinary.star");
    let another = another.to_str().unwrap();
    let ordinary = ordinary.to_str().unwrap();
    for (script, flags, expected) in [
        (another, vec!["--apply", "--allow-dirty"], "another pass"),
        (
            ordinary,
            vec!["--apply", "--allow-dirty"],
            "returned no edit set",
        ),
        (
            ordinary,
            vec!["--diff", "preview.patch"],
            "returned no edit set",
        ),
        (
            another,
            vec!["--apply", "--diff", "preview.patch"],
            "--diff",
        ),
        (another, vec!["--apply", "--base", "HEAD"], "--base"),
        (another, vec!["--allow-dirty"], "--apply"),
        (another, vec!["--mode", "dry-run", "--apply"], "--mode"),
        (
            another,
            vec!["--mode", "commit", "--diff", "preview.patch"],
            "--mode",
        ),
    ] {
        let output = run(
            config.path(),
            root.path(),
            &[&["run", script, "--no-sync"], flags.as_slice()].concat(),
        );
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
        assert!(output.stdout.is_empty());
        assert_eq!(
            fs::read_to_string(root.path().join("A.java")).unwrap(),
            original
        );
        assert!(!root.path().join("B.java").exists());
        assert!(!root.path().join("preview.patch").exists());
    }
}

/// Explicit staging modes on run share the options with legacy transforms
/// without invoking the transform writer or altering the preview.
#[test]
fn run_can_preview_a_staging_script_with_transaction_options() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let original = "class A {}\n";
    write(root.path(), "A.java", original);
    write(
        config.path(),
        "staging.star",
        "tx.insert('A.java', 0, '// staged\\n')\n42",
    );
    let script = config.path().join("staging.star");
    for flags in [
        &[][..],
        &["--mode", "read-only"],
        &["--apply", "--allow-dirty"],
    ] {
        let output = run(
            config.path(),
            root.path(),
            &[&["run", script.to_str().unwrap(), "--no-sync"], flags].concat(),
        );
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(stderr(&output).contains("read_only"), "{}", stderr(&output));
        assert_eq!(
            fs::read_to_string(root.path().join("A.java")).unwrap(),
            original
        );
    }
    let output = run(
        config.path(),
        root.path(),
        &[
            "run",
            script.to_str().unwrap(),
            "--no-sync",
            "--mode",
            "dry-run",
            "--format",
            "json",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["result"], 42);
    assert_eq!(value["tx"]["status"], "dry_run", "{value}");
    assert!(
        value["tx"]["diff"].as_str().unwrap().contains("+// staged"),
        "{value}"
    );
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        original
    );
}
