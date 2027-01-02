// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_core::join_path;
use vlie_workspace_writes::write::{normalize_for_dirty_check, parse_porcelain_z};

#[test]
fn parses_porcelain_z_modified_untracked_and_renamed() {
    let top = Path::new("/repo");
    let raw = b" M src/A.java\0?? src/New.kt\0R  src/NewName.java\0src/OldName.java\0";
    let dirty = parse_porcelain_z(top, raw);
    assert!(dirty.contains(&join_path(top, Path::new("src/A.java"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/New.kt"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/NewName.java"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/OldName.java"))));
    assert_eq!(dirty.len(), 4);
}

#[cfg(unix)]
#[test]
fn normalize_for_dirty_check_resolves_deleted_nested_dirs_through_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let expected = real
        .canonicalize()
        .unwrap()
        .join("src")
        .join("deleted_pkg")
        .join("Foo.java");
    let actual = normalize_for_dirty_check(&link.join("src/deleted_pkg/Foo.java"));
    assert_eq!(actual, expected);
}

#[test]
fn porcelain_skips_ignored_and_short_records_and_keeps_copy_endpoints() {
    let root = Path::new("workspace");
    let parsed = parse_porcelain_z(root, b"!! ignored\0XY\0C  new.java\0old.java\0 M next.kt\0");
    assert_eq!(parsed.len(), 3);
    for rel in ["new.java", "old.java", "next.kt"] {
        assert!(parsed.contains(&join_path(root, Path::new(rel))));
    }
}

#[test]
fn dirty_query_uses_the_process_port_and_propagates_errors() {
    use std::io;
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;
    use vlie_workspace_writes::write::{GitDirtyStatus, git_dirty_files_with_runner};

    let runner = MockProcessRunner::new();
    let repo = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    assert_eq!(
        git_dirty_files_with_runner(&root, Some(config.path()), &runner).unwrap(),
        GitDirtyStatus::NotVersionControlled
    );
    assert!(runner.recorded_requests().is_empty());
    let dot_git = root.join(".git");
    std::fs::create_dir_all(dot_git.join("refs")).unwrap();
    std::fs::create_dir_all(dot_git.join("objects")).unwrap();
    std::fs::write(dot_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    assert_eq!(
        git_dirty_files_with_runner(&root, Some(config.path()), &runner).unwrap(),
        GitDirtyStatus::Untrusted
    );
    assert!(runner.recorded_requests().is_empty());
    vlie_project_model::trust_workspace_in(&root, Some(config.path())).unwrap();
    runner.script_ok(
        "git",
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: b" M A.java\0?? B.kt\0".to_vec(),
            stderr: Vec::new(),
        },
    );
    let status = git_dirty_files_with_runner(&root, Some(config.path()), &runner).unwrap();
    let GitDirtyStatus::TrustedRepo { dirty } = status else {
        panic!("expected dirty paths");
    };
    let request = &runner.recorded_requests()[0];
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_CEILING_DIRECTORIES",
    ] {
        assert!(
            request.removed_envs.iter().any(|name| name == key),
            "missing removal {key}"
        );
    }
    assert_eq!(dirty.len(), 2);
    assert!(dirty.contains(&join_path(&root, Path::new("A.java"))));
    assert!(dirty.contains(&join_path(&root, Path::new("B.kt"))));
    assert_eq!(
        runner.recorded_requests(),
        [
            vlie_project_model::repo_group::git_read_request(&root, &root)
                .arg("status")
                .arg("--porcelain=v1")
                .arg("-z")
                .arg("-uall")
                .env("GIT_OPTIONAL_LOCKS", "0")
        ]
    );
    runner.script_err("git", io::ErrorKind::NotFound, "missing executable");
    assert_eq!(
        git_dirty_files_with_runner(&root, Some(config.path()), &runner)
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    runner.script_ok(
        "git",
        ProcessOutput {
            success: false,
            code: Some(128),
            stdout: Vec::new(),
            stderr: b"fatal: invalid repository\n".to_vec(),
        },
    );
    let error = git_dirty_files_with_runner(&root, Some(config.path()), &runner).unwrap_err();
    assert!(error.to_string().contains("128"));
    assert!(error.to_string().ends_with("fatal: invalid repository"));
    runner.script_ok(
        "git",
        ProcessOutput {
            success: false,
            code: None,
            stdout: b" M Untrusted.java\0".to_vec(),
            stderr: b"  interrupted\n".to_vec(),
        },
    );
    assert_eq!(
        git_dirty_files_with_runner(&root, Some(config.path()), &runner)
            .unwrap_err()
            .to_string(),
        "git status failed (terminated without an exit code): interrupted"
    );
}
