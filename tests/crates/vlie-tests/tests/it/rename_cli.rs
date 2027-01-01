// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use crate::script_cli::{run, stderr, write};

#[test]
fn rename_previews_applies_and_refuses_dirty_cross_language_edits() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let config = tempfile::tempdir().unwrap();
    let java = "package p;\npublic class A {\n    \
        public static int area() { return 1; }\n    \
        public static int other() { return 2; }\n}\n";
    let kotlin = "package p\nfun use() = A.area()\n";
    write(root, "src/p/A.java", java);
    write(root, "src/p/Use.kt", kotlin);
    let run = |args: &[&str]| run(config.path(), root, args);
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    };
    git(&["init"]);
    git(&["add", "src"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "initial",
    ]);
    let trust = run(&["trust", "--grant"]);
    assert!(trust.status.success(), "{}", stderr(&trust));
    let preview = run(&["rename", "p.A#area", "size", "--no-sync"]);
    assert!(preview.status.success(), "{}", stderr(&preview));
    let diff = String::from_utf8(preview.stdout).unwrap();
    assert!(
        diff.contains("A.java") && diff.contains("Use.kt") && diff.contains("A.size()"),
        "{diff}"
    );
    assert_eq!(fs::read_to_string(root.join("src/p/A.java")).unwrap(), java);
    assert_eq!(
        fs::read_to_string(root.join("src/p/Use.kt")).unwrap(),
        kotlin
    );
    let changed = format!("{java}// changed\n");
    write(root, "src/p/A.java", &changed);
    let refused = run(&["rename", "p.A#area", "size", "--apply", "--no-sync"]);
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(stderr(&refused).contains("A.java"));
    assert_eq!(
        fs::read_to_string(root.join("src/p/A.java")).unwrap(),
        changed
    );
    assert_eq!(
        fs::read_to_string(root.join("src/p/Use.kt")).unwrap(),
        kotlin
    );
    let applied = run(&[
        "rename",
        "p.A#area",
        "size",
        "--apply",
        "--allow-dirty",
        "--no-sync",
    ]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        fs::read_to_string(root.join("src/p/A.java")).unwrap(),
        changed.replace("area", "size")
    );
    assert_eq!(
        fs::read_to_string(root.join("src/p/Use.kt")).unwrap(),
        kotlin.replace("area", "size")
    );
    let checked = run(&["check", "--no-sync"]);
    assert!(
        checked.status.success(),
        "{}\n{}",
        stderr(&checked),
        String::from_utf8_lossy(&checked.stdout)
    );
    git(&["add", "src"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "renamed",
    ]);
    let clean_apply = run(&["rename", "p.A#size", "area", "--apply", "--no-sync"]);
    assert!(clean_apply.status.success(), "{}", stderr(&clean_apply));
    assert_eq!(
        fs::read_to_string(root.join("src/p/A.java")).unwrap(),
        changed
    );
    assert_eq!(
        fs::read_to_string(root.join("src/p/Use.kt")).unwrap(),
        kotlin
    );
}

#[test]
fn rename_path_targets_move_type_and_resolve_kotlin_declaration() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    let java = "package p;\npublic class Color {}\n";
    write(root, "src/p/Color.java", java);
    write(root, "src/p/Use.kt", "package p\nfun make() = Color()\n");
    let run = |args: &[&str]| run(config.path(), root, args);
    for target in ["src/p/Color.java::Color", "src/p/Color.java:2:14"] {
        let preview = run(&["rename", target, "Hue", "--no-sync"]);
        assert!(preview.status.success(), "{}", stderr(&preview));
        let diff = String::from_utf8(preview.stdout).unwrap();
        assert!(diff.contains("rename to src/p/Hue.java"), "{diff}");
        assert_eq!(
            fs::read_to_string(root.join("src/p/Color.java")).unwrap(),
            java
        );
    }
    let applied = run(&[
        "rename",
        "src/p/Color.java::Color",
        "Hue",
        "--apply",
        "--allow-dirty",
        "--no-sync",
    ]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert!(!root.join("src/p/Color.java").exists());
    assert_eq!(
        fs::read_to_string(root.join("src/p/Hue.java")).unwrap(),
        java.replace("Color", "Hue")
    );
    let applied = run(&[
        "rename",
        "src/p/Use.kt:2:5",
        "create",
        "--apply",
        "--allow-dirty",
        "--no-sync",
    ]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        fs::read_to_string(root.join("src/p/Use.kt")).unwrap(),
        "package p\nfun create() = Hue()\n"
    );
}

#[test]
fn rename_refuses_synthetic_members_without_editing_their_source() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    let java = "package p; public enum Color { RED }\n";
    let kotlin = "package p\nenum class KE { RED }\ndata class D(val name: String)\n";
    write(root, "src/p/Color.java", java);
    write(root, "src/p/KE.kt", kotlin);
    for target in [
        "p.Color#values",
        "p.Color#valueOf",
        "p.KE#values",
        "p.KE#entries",
        "p.D#copy",
        "p.D#component1",
    ] {
        let refused = run(
            config.path(),
            root,
            &[
                "rename",
                target,
                "renamed",
                "--apply",
                "--allow-dirty",
                "--no-sync",
            ],
        );
        assert_eq!(
            refused.status.code(),
            Some(2),
            "{target}: {}",
            stderr(&refused)
        );
        assert!(
            stderr(&refused).contains("written name"),
            "{target}: {}",
            stderr(&refused)
        );
        assert_eq!(
            fs::read_to_string(root.join("src/p/Color.java")).unwrap(),
            java
        );
        assert_eq!(
            fs::read_to_string(root.join("src/p/KE.kt")).unwrap(),
            kotlin
        );
    }
}

#[test]
fn rename_reports_relative_ambiguous_candidates_and_rejects_dirty_preview_flag() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    write(root, "one/Box.java", "package p; class Box {}\n");
    write(
        root,
        "two/Box.java",
        "package p; class Box { int value; }\n",
    );
    let ambiguous = run(
        config.path(),
        root,
        &["rename", "p.Box", "New", "--no-sync"],
    );
    assert_eq!(ambiguous.status.code(), Some(3), "{}", stderr(&ambiguous));
    let error = stderr(&ambiguous);
    assert!(
        error.contains("one/Box.java::Box") && error.contains("two/Box.java::Box"),
        "{error}"
    );
    assert!(!error.contains(root.to_string_lossy().as_ref()), "{error}");
    for target in ["one/Box.java::Box", "two/Box.java::Box"] {
        let preview = run(config.path(), root, &["rename", target, "New", "--no-sync"]);
        assert!(preview.status.success(), "{target}: {}", stderr(&preview));
    }
    for target in ["::Box", ":1:1"] {
        let invalid = run(config.path(), root, &["rename", target, "New", "--no-sync"]);
        assert_eq!(
            invalid.status.code(),
            Some(2),
            "{target}: {}",
            stderr(&invalid)
        );
        assert!(stderr(&invalid).contains("invalid declaration target"));
    }
    let flag = run(
        config.path(),
        root,
        &["rename", "p.Box", "New", "--allow-dirty", "--no-sync"],
    );
    assert_eq!(flag.status.code(), Some(2), "{}", stderr(&flag));
    assert!(stderr(&flag).contains("--apply"));
}

#[test]
fn rename_refuses_edits_to_generated_references() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    let java = "package p; public class A { public static int area() { return 1; } }\n";
    let generated = "package p; class Use { int f() { return A.area(); } }\n";
    write(root, "src/p/A.java", java);
    write(
        root,
        "target/generated-sources/annotations/p/Use.java",
        generated,
    );
    write(root, "pom.xml", "<project/>\n");
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": vlie_sync_dispatch::collect_build_file_hashes(root, None),
        "build_system": "maven",
        "modules": [{
            "id": ":",
            "source_roots": [
                {"path": "src", "kind": "source", "language": "java"},
                {"path": "target/generated-sources/annotations", "kind": "source",
                 "language": "java", "generated": true}
            ],
            "dependencies": []
        }]
    });
    write(root, ".vlie/project.json", &model.to_string());
    let refused = run(
        config.path(),
        root,
        &[
            "rename",
            "p.A#area",
            "size",
            "--apply",
            "--allow-dirty",
            "--no-sync",
        ],
    );
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("generated") && stderr(&refused).contains("Use.java"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fs::read_to_string(root.join("src/p/A.java")).unwrap(), java);
    assert_eq!(
        fs::read_to_string(root.join("target/generated-sources/annotations/p/Use.java")).unwrap(),
        generated
    );
}

#[test]
fn rename_refuses_missing_library_and_conflicting_targets() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    let java = "package p; class A { void area() {} void other() {} }\n";
    write(root, "src/p/A.java", java);
    let run = |args: &[&str]| run(config.path(), root, args);
    let missing = run(&["rename", "p.A#missing", "newName", "--no-sync"]);
    assert_eq!(missing.status.code(), Some(3), "{}", stderr(&missing));
    for (target, name, reason) in [
        ("p.A#area", "other", "other"),
        ("java.lang.String", "Other", "library"),
    ] {
        let refused = run(&[
            "rename",
            target,
            name,
            "--apply",
            "--allow-dirty",
            "--no-sync",
        ]);
        assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
        assert!(stderr(&refused).contains(reason), "{}", stderr(&refused));
        assert_eq!(fs::read_to_string(root.join("src/p/A.java")).unwrap(), java);
    }
}

#[test]
fn rename_constructor_and_record_accessor_keep_their_shared_written_names() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = root.path();
    write(
        root,
        "src/p/Point.java",
        "package p; public record Point(int x) {}\n",
    );
    let run = |args: &[&str]| run(config.path(), root, args);
    let constructor = run(&["rename", "p.Point#<init>(int)", "Pos", "--no-sync"]);
    assert!(constructor.status.success(), "{}", stderr(&constructor));
    assert!(String::from_utf8_lossy(&constructor.stdout).contains("rename to src/p/Pos.java"));
    let accessor = run(&[
        "rename",
        "p.Point#x()",
        "y",
        "--apply",
        "--allow-dirty",
        "--no-sync",
    ]);
    assert!(accessor.status.success(), "{}", stderr(&accessor));
    assert_eq!(
        fs::read_to_string(root.join("src/p/Point.java")).unwrap(),
        "package p; public record Point(int y) {}\n"
    );
}

#[test]
fn rename_warns_when_platform_library_is_missing() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let platform = tempfile::tempdir().unwrap();
    let jar = platform.path().join("kotlin-stdlib.jar");
    crate::script_cli::write_jar(&jar, &[("kotlin/Placeholder", None)]);
    write(root.path(), "src/p/Use.kt", "package p\nfun area() = 1\n");
    let applied = crate::script_cli::vlie(config.path())
        .current_dir(root.path())
        .env("KOTLIN_STDLIB", jar)
        .args([
            "rename",
            "p.area",
            "size",
            "--apply",
            "--allow-dirty",
            "--no-sync",
        ])
        .output()
        .unwrap();
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert!(
        stderr(&applied).contains("rename may miss library overrides"),
        "{}",
        stderr(&applied)
    );
    assert_eq!(
        fs::read_to_string(root.path().join("src/p/Use.kt")).unwrap(),
        "package p\nfun size() = 1\n"
    );
}

#[test]
fn rename_script_preview_refuses_synthetic_members() {
    let root = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "src/p/Color.java",
        "package p; enum Color { RED }\n",
    );
    let result = run(
        config.path(),
        root.path(),
        &[
            "eval",
            "rename_preview(workspace.find('p.Color#values').items[0], 'all')",
            "--no-sync",
        ],
    );
    assert_eq!(result.status.code(), Some(2), "{}", stderr(&result));
    assert!(
        stderr(&result).contains("written name"),
        "{}",
        stderr(&result)
    );
}
