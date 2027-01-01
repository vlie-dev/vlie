// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for `vlie fix` and `vlie check` text fix lines
//! (`SPC-0750`, `SPC-0760`, `SPC-0370`, `SPC-0755`, `REQ-0732`, `REQ-0733`).

use std::fs;
use std::path::Path;

use crate::daemon::Home;
use crate::daemon::address::unused_address;

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dirs");
    }
    fs::write(path, content).expect("write test file");
}

fn setup_polyglot_project() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().expect("create tempdir");
    let root = tmp.path();
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [
                {"path": "src/main/java", "kind": "source", "language": "java"},
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "dependencies": []
        }]
    });
    write_file(&root.join(".vlie/project.json"), &model.to_string());
    write_file(
        &root.join("src/main/java/dep/Helper.java"),
        "package dep;\n\npublic class Helper {}\n",
    );
    write_file(
        &root.join("src/main/java/dep/Unused.java"),
        "package dep;\n\npublic class Unused {}\n",
    );
    write_file(
        &root.join("src/main/kotlin/dep/KtHelper.kt"),
        "package dep\n\nclass KtHelper\n",
    );
    tmp
}

fn extract_run_id(stderr: &str) -> String {
    let marker = "--discard ";
    let start = stderr
        .find(marker)
        .unwrap_or_else(|| panic!("expected `{marker}<run_id>` in stderr:\n{stderr}"))
        + marker.len();
    stderr[start..]
        .split(|ch: char| ch.is_whitespace() || ch == ':')
        .next()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| panic!("expected non-empty run id in stderr:\n{stderr}"))
        .to_owned()
}

/// Preview prints a unified diff without writing; `--apply` writes through the
/// shared atomic writer. Covers both Java and Kotlin `add-import`, plus
/// `vlie check` text `fix:` lines and `compact` omission (`REQ-0733`).
#[test]
fn fix_preview_and_apply_java_and_kotlin_add_import() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();

    let java_rel = "src/main/java/app/UseHelper.java";
    let java_path = root.join(java_rel);
    let java_src = "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n";
    write_file(&java_path, java_src);

    let kt_rel = "src/main/kotlin/app/UseKtHelper.kt";
    let kt_path = root.join(kt_rel);
    let kt_src = "package app\n\nclass UseKtHelper {\n    val h: KtHelper? = null\n}\n";
    write_file(&kt_path, kt_src);

    // Default `text` check prints `fix:` lines for both Java and Kotlin.
    let check_text = crate::vlie_command()
        .current_dir(root)
        .args(["check", "--no-sync", "--quiet"])
        .output()
        .expect("run vlie check text");
    let text_out = String::from_utf8_lossy(&check_text.stdout);
    assert!(
        text_out.contains(&format!(
            " fix: vlie fix {java_rel}:4:5 --fix add-import:dep.Helper"
        )),
        "expected Java fix line in text output:\n{text_out}"
    );
    assert!(
        text_out.contains(&format!(
            " fix: vlie fix {kt_rel}:4:12 --fix add-import:dep.KtHelper"
        )),
        "expected Kotlin fix line in text output:\n{text_out}"
    );

    // `compact` format prints no fix lines (REQ-3214).
    let check_compact = crate::vlie_command()
        .current_dir(root)
        .args(["check", "--no-sync", "--quiet", "--format", "compact"])
        .output()
        .expect("run vlie check compact");
    let compact_out = String::from_utf8_lossy(&check_compact.stdout);
    assert!(
        !compact_out.contains("fix:"),
        "compact must not print fix lines:\n{compact_out}"
    );

    // Java preview: prints unified diff, leaves disk untouched (no `--no-sync`).
    let java_preview = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
        ])
        .output()
        .expect("run java fix preview");
    assert!(
        java_preview.status.success(),
        "java preview failed: {}",
        String::from_utf8_lossy(&java_preview.stderr)
    );
    let java_diff = String::from_utf8_lossy(&java_preview.stdout);
    assert!(
        java_diff.contains("+import dep.Helper;"),
        "expected import diff:\n{java_diff}"
    );
    assert_eq!(fs::read_to_string(&java_path).unwrap(), java_src);

    // Java apply: writes import to disk.
    let java_apply = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run java fix apply");
    assert!(
        java_apply.status.success(),
        "java apply failed: {}",
        String::from_utf8_lossy(&java_apply.stderr)
    );
    let java_after = fs::read_to_string(&java_path).unwrap();
    assert!(
        java_after.contains("import dep.Helper;"),
        "expected applied Java import:\n{java_after}"
    );

    // Kotlin preview: prints unified diff, leaves disk untouched.
    let kt_preview = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{kt_rel}:4:12"),
            "--fix",
            "add-import:dep.KtHelper",
        ])
        .output()
        .expect("run kotlin fix preview");
    assert!(
        kt_preview.status.success(),
        "kotlin preview failed: {}",
        String::from_utf8_lossy(&kt_preview.stderr)
    );
    let kt_diff = String::from_utf8_lossy(&kt_preview.stdout);
    assert!(
        kt_diff.contains("+import dep.KtHelper"),
        "expected kotlin import diff:\n{kt_diff}"
    );
    assert_eq!(fs::read_to_string(&kt_path).unwrap(), kt_src);

    // Kotlin apply: writes import to disk.
    let kt_apply = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{kt_rel}:4:12"),
            "--fix",
            "add-import:dep.KtHelper",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run kotlin fix apply");
    assert!(
        kt_apply.status.success(),
        "kotlin apply failed: {}",
        String::from_utf8_lossy(&kt_apply.stderr)
    );
    let kt_after = fs::read_to_string(&kt_path).unwrap();
    assert!(
        kt_after.contains("import dep.KtHelper"),
        "expected applied Kotlin import:\n{kt_after}"
    );
}

/// Preview and missing-fix paths stay strictly read-only on stale and unsynced
/// build projects without `--no-sync` (never running sync or writing
/// `.vlie/project.json`).
#[test]
fn fix_preview_and_missing_fix_do_not_auto_sync_or_write() {
    // 1. Stale model (build file newer than `.vlie/project.json`): preview and
    // missing-fix read the existing model without auto-syncing.
    let stale = setup_polyglot_project();
    let stale_root = stale.path();
    let model_path = stale_root.join(".vlie/project.json");
    let model_before = fs::read_to_string(&model_path).unwrap();
    write_file(&stale_root.join("pom.xml"), "<project><stale/></project>");

    let java_rel = "src/main/java/app/UseHelper.java";
    let java_path = stale_root.join(java_rel);
    let original = "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n";
    write_file(&java_path, original);

    let preview = crate::vlie_command()
        .current_dir(stale_root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
        ])
        .output()
        .expect("run preview on stale model without --no-sync");
    assert!(
        preview.status.success(),
        "preview failed: {}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert!(String::from_utf8_lossy(&preview.stdout).contains("+import dep.Helper;"));
    assert_eq!(fs::read_to_string(&model_path).unwrap(), model_before);
    assert_eq!(fs::read_to_string(&java_path).unwrap(), original);

    let missing = crate::vlie_command()
        .current_dir(stale_root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:no.such.Type",
        ])
        .output()
        .expect("run missing fix on stale model without --no-sync");
    assert_eq!(missing.status.code(), Some(3));
    assert_eq!(fs::read_to_string(&model_path).unwrap(), model_before);
    assert_eq!(fs::read_to_string(&java_path).unwrap(), original);

    // 2. Unsynced project (no `.vlie/project.json`): neither preview nor
    // missing-fix creates `.vlie/project.json`.
    let unsynced = tempfile::TempDir::new().expect("create unsynced tempdir");
    let unsynced_root = unsynced.path();
    write_file(&unsynced_root.join("pom.xml"), "<project/>");
    let unsynced_java = unsynced_root.join(java_rel);
    write_file(&unsynced_java, original);

    let unsynced_missing = crate::vlie_command()
        .current_dir(unsynced_root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:no.such.Type",
        ])
        .output()
        .expect("run missing fix on unsynced project without --no-sync");
    assert_eq!(unsynced_missing.status.code(), Some(3));
    assert!(
        !unsynced_root.join(".vlie/project.json").exists(),
        "missing-fix must not auto-sync or write .vlie/project.json"
    );
    assert_eq!(fs::read_to_string(&unsynced_java).unwrap(), original);
}

/// `vlie fix <path> --fix organize-imports` and `--fix fix-all` work on file
/// targets in both preview and `--apply` modes.
#[test]
fn fix_file_targets_organize_imports_and_fix_all() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();

    let organize_rel = "src/main/java/app/Messy.java";
    let organize_path = root.join(organize_rel);
    let organize_orig = "package app;\n\nimport dep.Unused;\nimport dep.Helper;\n\npublic class Messy {\n    Helper h;\n}\n";
    write_file(&organize_path, organize_orig);

    let preview = crate::vlie_command()
        .current_dir(root)
        .args(["fix", organize_rel, "--fix", "organize-imports"])
        .output()
        .expect("run organize-imports preview");
    assert!(
        preview.status.success(),
        "organize-imports preview failed: {}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let diff = String::from_utf8_lossy(&preview.stdout);
    assert!(
        diff.contains("-import dep.Unused;"),
        "expected unused import removal in diff:\n{diff}"
    );
    assert_eq!(fs::read_to_string(&organize_path).unwrap(), organize_orig);

    let applied = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            organize_rel,
            "--fix",
            "organize-imports",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run organize-imports apply");
    assert!(
        applied.status.success(),
        "organize-imports apply failed: {}",
        String::from_utf8_lossy(&applied.stderr)
    );
    let after = fs::read_to_string(&organize_path).unwrap();
    assert!(after.contains("import dep.Helper;"), "{after}");
    assert!(!after.contains("dep.Unused"), "{after}");

    // File-level `fix-all`: removes unused import and adds sole missing import.
    let fix_all_rel = "src/main/java/app/FixAllTarget.java";
    let fix_all_path = root.join(fix_all_rel);
    let fix_all_orig =
        "package app;\n\nimport dep.Unused;\n\npublic class FixAllTarget {\n    Helper h;\n}\n";
    write_file(&fix_all_path, fix_all_orig);

    let fix_all_preview = crate::vlie_command()
        .current_dir(root)
        .args(["fix", fix_all_rel, "--fix", "fix-all"])
        .output()
        .expect("run fix-all preview");
    assert!(
        fix_all_preview.status.success(),
        "fix-all preview failed: {}",
        String::from_utf8_lossy(&fix_all_preview.stderr)
    );
    let fix_all_diff = String::from_utf8_lossy(&fix_all_preview.stdout);
    assert!(
        fix_all_diff.contains("+import dep.Helper;")
            && fix_all_diff.contains("-import dep.Unused;"),
        "expected fix-all diff:\n{fix_all_diff}"
    );
    assert_eq!(fs::read_to_string(&fix_all_path).unwrap(), fix_all_orig);

    let fix_all_apply = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            fix_all_rel,
            "--fix",
            "fix-all",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run fix-all apply");
    assert!(
        fix_all_apply.status.success(),
        "fix-all apply failed: {}",
        String::from_utf8_lossy(&fix_all_apply.stderr)
    );
    let fix_all_after = fs::read_to_string(&fix_all_path).unwrap();
    assert!(
        fix_all_after.contains("import dep.Helper;"),
        "{fix_all_after}"
    );
    assert!(!fix_all_after.contains("dep.Unused"), "{fix_all_after}");
}

/// An identifier not offered at the target position, a position with no
/// offering diagnostic (even where a range refactoring exists), or a missing
/// file exits 3, lists the fixes offered on that line, and changes nothing.
#[test]
fn fix_missing_identifier_or_non_diagnostic_position_exits_3() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();

    let java_rel = "src/main/java/app/UseHelper.java";
    let java_path = root.join(java_rel);
    let original = "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n";
    write_file(&java_path, original);

    let wrong_id = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:no.such.Type",
        ])
        .output()
        .expect("run fix with unknown id");
    assert_eq!(wrong_id.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&wrong_id.stderr);
    assert!(
        stderr.contains("add-import:dep.Helper"),
        "expected offered fix on line 4 to be listed:\n{stderr}"
    );
    assert_eq!(fs::read_to_string(&java_path).unwrap(), original);

    // Position with no diagnostic (an unannotated override method that would
    // offer the `add-override` refactoring in an editor, but has no diagnostic).
    write_file(
        &root.join("src/main/java/app/Base.java"),
        "package app;\n\npublic class Base {\n    public void run() {}\n}\n",
    );
    let sub_rel = "src/main/java/app/Sub.java";
    let sub_path = root.join(sub_rel);
    let sub_src = "package app;\n\npublic class Sub extends Base {\n    public void run() {}\n}\n";
    write_file(&sub_path, sub_src);

    let no_diag = crate::vlie_command()
        .current_dir(root)
        .args(["fix", &format!("{sub_rel}:4:17"), "--fix", "add-override"])
        .output()
        .expect("run fix on diagnostic-free position");
    assert_eq!(no_diag.status.code(), Some(3));
    assert_eq!(fs::read_to_string(&sub_path).unwrap(), sub_src);

    let missing_file = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            "src/main/java/app/DoesNotExist.java:1:1",
            "--fix",
            "remove-import",
        ])
        .output()
        .expect("run fix with missing file");
    assert_eq!(missing_file.status.code(), Some(3));
    assert_eq!(fs::read_to_string(&java_path).unwrap(), original);
}

/// `--apply` refuses a fix that would edit a generated file, names the file
/// and leaves it as it is, in Java and Kotlin (`REQ-0651`).
#[test]
fn fix_apply_refuses_a_generated_file() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();
    for (rel, source, id) in [
        (
            "src/main/java/build/generated/app/UseHelper.java",
            "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n",
            "add-import:dep.Helper",
        ),
        (
            "src/main/kotlin/build/generated/app/UseKtHelper.kt",
            "package app\n\nclass UseKtHelper {\n    val h: KtHelper? = null\n}\n",
            "add-import:dep.KtHelper",
        ),
    ] {
        let path = root.join(rel);
        write_file(&path, source);
        let column = if rel.ends_with(".kt") { 12 } else { 5 };
        let applied = crate::vlie_command()
            .current_dir(root)
            .args([
                "fix",
                &format!("{rel}:4:{column}"),
                "--fix",
                id,
                "--apply",
                "--allow-dirty",
            ])
            .output()
            .expect("run fix on a generated file");
        let stderr = String::from_utf8_lossy(&applied.stderr);
        assert_eq!(applied.status.code(), Some(2), "{stderr}");
        assert!(
            stderr.contains("generated") && stderr.contains(rel.rsplit('/').next().unwrap()),
            "{stderr}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    }
}

/// Emitted `fix:` commands work verbatim when pasted from outside the project
/// root and when the relative target path starts with `-` (`REQ-0733`).
#[test]
fn check_fix_command_round_trips_outside_project_root_and_with_leading_hyphen_path() {
    let tmp = tempfile::TempDir::new().expect("create project tempdir");
    let root = tmp.path();
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [
                {"path": ".", "kind": "source", "language": "java"}
            ],
            "dependencies": []
        }]
    });
    write_file(&root.join(".vlie/project.json"), &model.to_string());
    write_file(
        &root.join("dep/Helper.java"),
        "package dep;\n\npublic class Helper {}\n",
    );
    write_file(
        &root.join("-weird/UseHelper.java"),
        "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n",
    );

    let outside = tempfile::TempDir::new().expect("create outside tempdir");
    let check = crate::vlie_command()
        .current_dir(outside.path())
        .args(["check", "--no-sync", "--quiet", "--project"])
        .arg(root)
        .output()
        .expect("run check from outside root");
    let stdout = String::from_utf8_lossy(&check.stdout);
    let fix_line = stdout
        .lines()
        .find(|line| line.starts_with(" fix: vlie fix "))
        .unwrap_or_else(|| panic!("expected fix line in check output:\n{stdout}"));
    let command_text = fix_line
        .strip_prefix(" fix: vlie ")
        .expect("fix line prefix");
    let words = shlex::split(command_text)
        .unwrap_or_else(|| panic!("fix command should parse as POSIX shell words: {command_text}"));
    assert!(
        words.iter().any(|w| w == "--project-dir"),
        "expected --project-dir in emitted command: {words:?}"
    );
    assert!(
        words.iter().any(|w| w.starts_with("./-weird/")),
        "expected ./-weird/ prefix in emitted command: {words:?}"
    );

    // Execute the emitted command verbatim from outside the project root.
    let round_trip = crate::vlie_command()
        .current_dir(outside.path())
        .args(&words)
        .output()
        .expect("run emitted fix command");
    assert!(
        round_trip.status.success(),
        "emitted fix command failed: {}",
        String::from_utf8_lossy(&round_trip.stderr)
    );
    let diff = String::from_utf8_lossy(&round_trip.stdout);
    assert!(
        diff.contains("+import dep.Helper;"),
        "expected unified diff from pasted command:\n{diff}"
    );
}

/// `--restore <run>` and `--discard <run>` recover actual writer-produced
/// interrupted runs (left by `--inject-stop`), refusing writes with exit 2
/// while an unfinished run exists, restoring pre-run source on `--restore`,
/// and preserving committed source on `--discard`.
#[test]
fn fix_restore_and_discard_recover_writer_injected_stop() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();

    let java_rel = "src/main/java/app/UseHelper.java";
    let java_path = root.join(java_rel);
    let pre_run = "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n";
    write_file(&java_path, pre_run);

    let kt_rel = "src/main/kotlin/app/UseKtHelper.kt";
    let kt_path = root.join(kt_rel);
    write_file(
        &kt_path,
        "package app\n\nclass UseKtHelper {\n    val h: KtHelper? = null\n}\n",
    );

    // Trigger a real writer-produced stop before run cleanup.
    let stopped_1 = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
            "--apply",
            "--allow-dirty",
            "--inject-stop",
        ])
        .output()
        .expect("run apply with injected stop");
    assert_eq!(stopped_1.status.code(), Some(2));
    let run_id_1 = extract_run_id(&String::from_utf8_lossy(&stopped_1.stderr));
    let run_dir_1 = root.join(".vlie/transactions").join(&run_id_1);
    assert!(run_dir_1.join("manifest.json").is_file());
    assert!(
        fs::read_to_string(&java_path)
            .unwrap()
            .contains("import dep.Helper;")
    );

    // While the unfinished run exists, any write refuses with exit 2.
    let refused_kt = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{kt_rel}:4:12"),
            "--fix",
            "add-import:dep.KtHelper",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run kt apply with unfinished run");
    assert_eq!(
        refused_kt.status.code(),
        Some(2),
        "expected exit 2 on unfinished run: {}",
        String::from_utf8_lossy(&refused_kt.stderr)
    );
    assert!(
        String::from_utf8_lossy(&refused_kt.stderr).contains(&run_id_1),
        "expected run id in refusal stderr: {}",
        String::from_utf8_lossy(&refused_kt.stderr)
    );

    // `--restore <run>` restores `UseHelper.java` to its pre-run state and removes the run dir.
    let restored = crate::vlie_command()
        .current_dir(root)
        .args(["fix", "--restore", &run_id_1])
        .output()
        .expect("run fix --restore");
    assert!(
        restored.status.success(),
        "restore failed: {}",
        String::from_utf8_lossy(&restored.stderr)
    );
    assert_eq!(fs::read_to_string(&java_path).unwrap(), pre_run);
    assert!(
        !run_dir_1.exists(),
        "run directory should be removed after restore"
    );

    // Trigger a second real writer-produced stop and recover with `--discard <run>`.
    let stopped_2 = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
            "--apply",
            "--allow-dirty",
            "--inject-stop",
        ])
        .output()
        .expect("run second apply with injected stop");
    assert_eq!(stopped_2.status.code(), Some(2));
    let run_id_2 = extract_run_id(&String::from_utf8_lossy(&stopped_2.stderr));
    let run_dir_2 = root.join(".vlie/transactions").join(&run_id_2);
    assert!(run_dir_2.join("manifest.json").is_file());
    let committed_java = fs::read_to_string(&java_path).unwrap();
    assert!(committed_java.contains("import dep.Helper;"));

    let discarded = crate::vlie_command()
        .current_dir(root)
        .args(["fix", "--discard", &run_id_2])
        .output()
        .expect("run fix --discard");
    assert!(
        discarded.status.success(),
        "discard failed: {}",
        String::from_utf8_lossy(&discarded.stderr)
    );
    assert!(
        !run_dir_2.exists(),
        "run directory should be removed after discard"
    );
    // `--discard` preserves the committed source change.
    assert_eq!(fs::read_to_string(&java_path).unwrap(), committed_java);

    // Now `--apply` succeeds again.
    let kt_apply = crate::vlie_command()
        .current_dir(root)
        .args([
            "fix",
            &format!("{kt_rel}:4:12"),
            "--fix",
            "add-import:dep.KtHelper",
            "--apply",
            "--allow-dirty",
        ])
        .output()
        .expect("run kt apply after discard");
    assert!(
        kt_apply.status.success(),
        "apply after discard failed: {}",
        String::from_utf8_lossy(&kt_apply.stderr)
    );
    assert!(
        fs::read_to_string(&kt_path)
            .unwrap()
            .contains("import dep.KtHelper")
    );
}

/// `vlie fix` works through the local daemon and through a confined
/// `--path-map` attachment (preview, apply, recovery, and refusal of
/// out-of-workspace targets and `--inject-stop`).
#[test]
fn fix_works_through_daemon_and_confined_path_map_attachment() {
    let tmp = setup_polyglot_project();
    let root = tmp.path();
    let java_rel = "src/main/java/app/UseHelper.java";
    let java_path = root.join(java_rel);
    let java_src = "package app;\n\npublic class UseHelper {\n    Helper h;\n}\n";
    write_file(&java_path, java_src);

    // 1. Ordinary local daemon forwarding.
    let home = Home::new();
    let preview = home
        .vlie()
        .current_dir(root)
        .args([
            "fix",
            &format!("{java_rel}:4:5"),
            "--fix",
            "add-import:dep.Helper",
        ])
        .output()
        .expect("run fix preview via daemon");
    assert!(
        preview.status.success(),
        "daemon preview failed: {}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert!(String::from_utf8_lossy(&preview.stdout).contains("+import dep.Helper;"));
    assert_eq!(fs::read_to_string(&java_path).unwrap(), java_src);

    let stop_local = home.vlie().args(["daemon", "stop"]).output();
    assert!(stop_local.is_ok());

    // 2. Confined attachment with `--path-map` and `--allow-root`.
    let daemon_home = Home::new();
    let token_file = daemon_home.runtime().path().join("token");
    fs::write(&token_file, "fix-test-token\n").expect("write token file");
    let address = unused_address();

    let started = daemon_home
        .vlie()
        .args(["daemon", "start", "--listen", &address, "--token-file"])
        .arg(&token_file)
        .arg("--allow-root")
        .arg(root)
        .output()
        .expect("start confined daemon");
    assert!(
        started.status.success(),
        "start confined daemon failed: {}",
        String::from_utf8_lossy(&started.stderr)
    );

    let client_home = Home::new();
    let client_root = "/client-ws";
    let mapping = format!("{client_root}:{}", root.display());
    let run_mapped = |args: &[&str]| {
        client_home
            .vlie()
            .env("VLIE_DAEMON_ADDR", &address)
            .env("VLIE_DAEMON_TOKEN", "fix-test-token")
            .args(["--path-map", &mapping])
            .args(args)
            .output()
            .expect("run mapped vlie fix")
    };

    // Mapped preview succeeds.
    let mapped_preview = run_mapped(&[
        "fix",
        "--project-dir",
        client_root,
        &format!("{client_root}/{java_rel}:4:5"),
        "--fix",
        "add-import:dep.Helper",
    ]);
    assert!(
        mapped_preview.status.success(),
        "mapped preview failed: {}",
        String::from_utf8_lossy(&mapped_preview.stderr)
    );
    assert!(String::from_utf8_lossy(&mapped_preview.stdout).contains("+import dep.Helper;"));
    assert_eq!(fs::read_to_string(&java_path).unwrap(), java_src);

    // `--inject-stop` is refused in a confined attachment (exit 2).
    let refused_probe = run_mapped(&[
        "fix",
        "--project-dir",
        client_root,
        &format!("{client_root}/{java_rel}:4:5"),
        "--fix",
        "add-import:dep.Helper",
        "--apply",
        "--allow-dirty",
        "--inject-stop",
    ]);
    assert_eq!(refused_probe.status.code(), Some(2));

    // Target outside the mapped root is refused (exit 2).
    let refused_outside = run_mapped(&[
        "fix",
        "--project-dir",
        client_root,
        "/outside/Escape.java:1:1",
        "--fix",
        "remove-import",
    ]);
    assert_eq!(refused_outside.status.code(), Some(2));

    // Mapped `--apply --allow-dirty` writes to the daemon workspace.
    let mapped_apply = run_mapped(&[
        "fix",
        "--project-dir",
        client_root,
        &format!("{client_root}/{java_rel}:4:5"),
        "--fix",
        "add-import:dep.Helper",
        "--apply",
        "--allow-dirty",
    ]);
    assert!(
        mapped_apply.status.success(),
        "mapped apply failed: {}",
        String::from_utf8_lossy(&mapped_apply.stderr)
    );
    assert!(
        fs::read_to_string(&java_path)
            .unwrap()
            .contains("import dep.Helper;")
    );

    // Mapped recovery refusal on a missing run exits 2.
    let mapped_missing_restore =
        run_mapped(&["fix", "--project-dir", client_root, "--restore", "no-run"]);
    assert_eq!(mapped_missing_restore.status.code(), Some(2));

    let stop_confined = daemon_home.vlie().args(["daemon", "stop"]).output();
    assert!(stop_confined.is_ok());
}
