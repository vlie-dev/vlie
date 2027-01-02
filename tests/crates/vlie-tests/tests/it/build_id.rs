// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs the root package's build script on a scratch package to check that
//! the shared `build_id` follows the source revision (`REQ-0768`).

use std::path::Path;
use std::process::{Command, Output};

use vlie_store::STORE_FORMAT_VERSION;

/// A package of one binary that prints the `build_id` the script embeds.
fn scratch_package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for file in [
        "build.rs",
        "src/build_identity.rs",
        "crates/base/vlie-store/src/format_version.rs",
    ] {
        let copy = dir.path().join(file);
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::copy(workspace.join(file), copy).unwrap();
    }
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::create_dir_all(dir.path().join("skills")).unwrap();
    std::fs::write(dir.path().join("skills/.keep"), "").unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"scratch\"\nversion = \"1.2.3\"\nedition = \"2024\"\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("src/main.rs"),
        "fn main() { print!(\"{}\\n{}\", env!(\"VLIE_BUILD_ID\"), env!(\"VLIE_BUILD_COMMIT\")); }\n",
    )
    .unwrap();
    dir
}

/// `program` in `dir`, seeing no repository above `dir` and no revision from
/// the caller's environment.
fn isolated(program: &std::ffi::OsStr, dir: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("VLIE_BUILD_COMMIT")
        .env_remove("VLIE_TEST_UPGRADE_BUILD")
        .env_remove("CARGO_TARGET_DIR");
    command
}

fn isolated_cargo(dir: &Path) -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = isolated(&cargo, dir);
    vlie_test_support::isolate_cargo_environment(&mut command, &dir.join("target"));
    command
}

fn cargo_run(dir: &Path, commit: Option<&str>) -> Output {
    let mut command = isolated_cargo(dir);
    command
        .args(["run", "--quiet", "--offline", "--target-dir"])
        .arg(dir.join("target"));
    if let Some(commit) = commit {
        command.env("VLIE_BUILD_COMMIT", commit);
    }
    command.output().expect("cargo runs")
}

fn built_identity(dir: &Path, commit: Option<&str>) -> String {
    let output = cargo_run(dir, commit);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = isolated("git".as_ref(), dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The identity a debug build of the scratch package has at `commit`.
fn debug_id(commit: &str) -> String {
    format!("1.2.3+{commit}.debug.store{STORE_FORMAT_VERSION}")
}

fn expected_identity(commit: &str) -> String {
    format!("{}\n{commit}", debug_id(commit))
}

fn assert_names_head(dir: &Path) {
    let head = git(dir, &["rev-parse", "HEAD"]);
    assert_eq!(built_identity(dir, None), expected_identity(&head));
}

/// With reflogs off, a commit moves only the branch's ref, loose or packed.
#[test]
fn an_incremental_build_follows_a_commit_without_reflogs() {
    let dir = scratch_package();
    git(dir.path(), &["init", "--quiet"]);
    git(dir.path(), &["config", "core.logAllRefUpdates", "false"]);
    git(
        dir.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "1"],
    );
    let first = git(dir.path(), &["rev-parse", "HEAD"]);
    assert_names_head(dir.path());

    git(
        dir.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "2"],
    );
    // Test binaries can run after a checkout has moved. The original executable
    // must still report the revision captured by its build script.
    let executable = dir
        .path()
        .join("target/debug")
        .join(format!("scratch{}", std::env::consts::EXE_SUFFIX));
    let output = isolated(executable.as_os_str(), dir.path())
        .output()
        .expect("scratch runs");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        expected_identity(&first)
    );
    assert_names_head(dir.path());

    git(dir.path(), &["pack-refs", "--all"]);
    assert_names_head(dir.path());
    git(
        dir.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "3"],
    );
    assert_names_head(dir.path());
    assert!(!dir.path().join(".git/logs").exists(), "reflogs were on");
}

/// Without a checkout the revision is stated, and two states of the source
/// never share an identity by default.
#[test]
fn a_source_tree_without_git_states_its_revision() {
    let dir = scratch_package();

    let refused = cargo_run(dir.path(), None);
    assert!(!refused.status.success(), "{refused:?}");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("set VLIE_BUILD_COMMIT"), "{stderr}");

    assert_eq!(
        built_identity(dir.path(), Some("one")),
        expected_identity("one")
    );
    assert_eq!(
        built_identity(dir.path(), Some("two")),
        expected_identity("two")
    );
}

/// The test build switches both format identity and build identity without
/// modifying the source tree, even when reusing the Cargo target directory.
#[test]
fn a_test_upgrade_build_has_a_different_store_format() {
    let dir = scratch_package();
    std::fs::write(
        dir.path().join("src/main.rs"),
        r#"fn main() {
    print!("{} {}", env!("VLIE_BUILD_ID"), cfg!(vlie_test_upgrade_build));
}"#,
    )
    .unwrap();
    let ordinary = built_identity(dir.path(), Some("revision"));
    assert_eq!(ordinary, format!("{} false", debug_id("revision")));
    let upgraded = isolated_cargo(dir.path())
        .args(["run", "--quiet", "--offline", "--target-dir"])
        .arg(dir.path().join("target"))
        .env("VLIE_BUILD_COMMIT", "revision")
        .env("VLIE_TEST_UPGRADE_BUILD", "1")
        .output()
        .unwrap();
    assert!(upgraded.status.success(), "{upgraded:?}");
    assert_eq!(
        String::from_utf8(upgraded.stdout).unwrap(),
        "1.2.3+revision.debug.store4294967295 true"
    );
    assert_eq!(built_identity(dir.path(), Some("revision")), ordinary);
}

/// A linked worktree still embeds its `HEAD` commit even when the `git`
/// subprocess fails (for example under shared-repository contention or missing
/// `safe.directory` config).
#[cfg(unix)]
#[test]
fn a_linked_worktree_resolves_head_when_git_subprocess_fails() {
    let main_repo = scratch_package();
    git(main_repo.path(), &["init", "--quiet"]);
    git(main_repo.path(), &["add", "."]);
    git(main_repo.path(), &["commit", "--quiet", "-m", "initial"]);

    let worktree_parent = tempfile::tempdir().unwrap();
    let worktree_dir = worktree_parent.path().join("linked");
    git(
        main_repo.path(),
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked-branch",
            worktree_dir.to_str().unwrap(),
        ],
    );
    git(
        &worktree_dir,
        &["commit", "--quiet", "--allow-empty", "-m", "worktree"],
    );
    git(main_repo.path(), &["pack-refs", "--all"]);
    let head = git(&worktree_dir, &["rev-parse", "HEAD"]);

    // Shadow `git` with a failing shim so `build.rs` must fall back to reading
    // `.git` -> `gitdir` -> `commondir` -> `packed-refs`.
    let shim_dir = tempfile::tempdir().unwrap();
    let git_shim = shim_dir.path().join("git");
    vlie_test_support::write_executable(&git_shim, "#!/bin/sh\nexit 128\n").unwrap();

    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![shim_dir.path().to_path_buf()];
    paths.extend(std::env::split_paths(&path_var));
    let shadowed_path = std::env::join_paths(paths).unwrap();

    let output = isolated_cargo(&worktree_dir)
        .args(["run", "--quiet", "--offline", "--target-dir"])
        .arg(worktree_dir.join("target"))
        .env("PATH", shadowed_path)
        .output()
        .expect("cargo runs");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        expected_identity(&head)
    );
}

#[test]
fn revision_fallback_handles_detached_and_linked_worktree_refs_and_ceilings() {
    use vlie::build_identity::repository_revision;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = root.join(".git");
    std::fs::create_dir_all(&git).unwrap();
    let oid = "a".repeat(40);
    let other = "b".repeat(64);
    let head = git.join("HEAD");
    std::fs::write(&head, &oid).unwrap();
    let revision = repository_revision(root, None, &[]).unwrap();
    assert_eq!(revision.commit, oid);
    assert_eq!(revision.watch_paths.as_slice(), std::slice::from_ref(&head));
    assert!(repository_revision(root, None, &[root.to_owned()]).is_none());
    let override_dir =
        repository_revision(root, Some(Path::new(".git")), &[root.to_owned()]).unwrap();
    assert_eq!(override_dir.commit, oid);
    std::fs::write(&head, "not an oid").unwrap();
    assert!(repository_revision(root, None, &[]).is_none());

    let worktree = root.join("linked");
    let linked_git = git.join("worktrees/linked");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::create_dir_all(&linked_git).unwrap();
    std::fs::write(worktree.join(".git"), "gitdir: ../.git/worktrees/linked\n").unwrap();
    std::fs::write(linked_git.join("commondir"), "../..\n").unwrap();
    std::fs::write(linked_git.join("HEAD"), "ref: refs/heads/test\n").unwrap();
    let refs = git.join("refs/heads");
    std::fs::create_dir_all(&refs).unwrap();
    std::fs::write(
        git.join("packed-refs"),
        format!("# comment\n{oid} refs/heads/test\n^{other}\n"),
    )
    .unwrap();
    let revision = repository_revision(&worktree, None, &[]).unwrap();
    assert_eq!(revision.commit, oid);
    assert!(
        revision
            .watch_paths
            .iter()
            .any(|path| path.ends_with("packed-refs"))
    );
    std::fs::write(refs.join("test"), &other).unwrap();
    let revision = repository_revision(&worktree, None, &[]).unwrap();
    assert_eq!(revision.commit, other);
    assert!(
        revision
            .watch_paths
            .iter()
            .any(|path| path.ends_with("refs/heads/test"))
    );
    std::fs::remove_file(refs.join("test")).unwrap();
    std::fs::write(git.join("packed-refs"), "malformed refs/heads/test").unwrap();
    assert!(repository_revision(&worktree, None, &[]).is_none());
}

#[test]
fn revision_override_and_cargo_profile_handle_absent_and_invalid_values() {
    use vlie::build_identity::{profile, stated_commit};
    assert_eq!(
        stated_commit(Some("  source commit \n")),
        Some("source commit".to_owned())
    );
    assert!(stated_commit(Some(" ")).is_none());
    assert!(stated_commit(None).is_none());
    assert_eq!(
        profile(Path::new("target/dist/build/vlie-id/out")),
        Some("dist".to_owned())
    );
    assert!(profile(Path::new("target/dist/output")).is_none());
    assert!(profile(Path::new("build/output")).is_none());
}
