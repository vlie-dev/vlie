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
