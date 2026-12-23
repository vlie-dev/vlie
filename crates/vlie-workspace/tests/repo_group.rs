// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Repository group identity: sibling worktrees of one repository share an
//! id, found by reading `.git` files without starting `git`.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;
use vlie_workspace::{RepoGroupId, discover_repo_group, repo_group_id};

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?} failed");
}

/// A repository with one commit at `dir`.
fn init(dir: &Path) {
    fs::create_dir_all(dir).expect("create dir");
    git(dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("a.txt"), "a").expect("write file");
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

fn group(dir: &Path) -> RepoGroupId {
    discover_repo_group(dir).expect("inside a repository")
}

/// `git rev-parse --git-common-dir` for `dir`, canonicalized.
fn git_common_dir(dir: &Path) -> std::path::PathBuf {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .expect("git runs");
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).expect("utf-8 path");
    Path::new(text.trim())
        .canonicalize()
        .expect("common dir exists")
}

#[test]
fn main_and_linked_worktrees_share_a_group() {
    let tmp = TempDir::new().unwrap();
    let main = tmp.path().join("main");
    init(&main);
    let linked = tmp.path().join("linked");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "other",
        ],
    );
    assert_eq!(group(&main), group(&linked));
    assert_eq!(git_common_dir(&main), git_common_dir(&linked));
}

#[test]
fn separate_clones_differ() {
    let tmp = TempDir::new().unwrap();
    let origin = tmp.path().join("origin");
    init(&origin);
    let clone = tmp.path().join("clone");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert_ne!(group(&origin), group(&clone));
}

#[test]
fn subdirectory_belongs_to_the_enclosing_repository() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    init(&repo);
    let sub = repo.join("src/deep");
    fs::create_dir_all(&sub).unwrap();
    assert_eq!(group(&sub), group(&repo));
}

#[test]
fn relative_gitdir_resolves_against_the_root() {
    let tmp = TempDir::new().unwrap();
    let main = tmp.path().join("main");
    init(&main);
    let linked = tmp.path().join("linked");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "other",
        ],
    );
    let gitdir = fs::read_dir(main.join(".git/worktrees"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let relative = pathdiff(&gitdir, &linked);
    fs::write(linked.join(".git"), format!("gitdir: {relative}\n")).unwrap();
    assert_eq!(group(&linked), group(&main));
}

/// `to` relative to `from`, for two sibling directories under one parent.
fn pathdiff(to: &Path, from: &Path) -> String {
    let parent = from.parent().expect("has parent");
    format!(
        "../{}",
        to.strip_prefix(parent).expect("under parent").display()
    )
}

#[test]
fn gitdir_without_commondir_is_its_own_common_dir() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real.git");
    fs::create_dir_all(&real).unwrap();
    let root = tmp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join(".git"), "gitdir: ../real.git\n").unwrap();
    let other = tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
    assert_eq!(group(&root), group(&other));
}

#[test]
fn submodule_is_a_group_of_its_own() {
    let tmp = TempDir::new().unwrap();
    let sub_origin = tmp.path().join("sub-origin");
    init(&sub_origin);
    let parent = tmp.path().join("parent");
    init(&parent);
    git(
        &parent,
        &[
            "submodule",
            "add",
            "-q",
            sub_origin.to_str().unwrap(),
            "sub",
        ],
    );
    let sub = parent.join("sub");
    assert!(sub.join(".git").is_file());
    assert_ne!(group(&sub), group(&parent));
    assert!(git_common_dir(&sub).starts_with(parent.join(".git/modules").canonicalize().unwrap()));
}

#[test]
fn non_git_directory_has_no_group_and_is_its_own() {
    let tmp = TempDir::new().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    assert_eq!(discover_repo_group(&a), None);
    assert_ne!(repo_group_id(&a), repo_group_id(&b));
    assert_eq!(repo_group_id(&a), repo_group_id(&a));
}

#[test]
fn malformed_gitfile_has_no_group() {
    let tmp = TempDir::new().unwrap();
    fs::write(tmp.path().join(".git"), "not a gitfile\n").unwrap();
    assert_eq!(discover_repo_group(tmp.path()), None);
}

#[test]
fn cache_dir_is_under_repos() {
    let tmp = TempDir::new().unwrap();
    let id = repo_group_id(tmp.path());
    let dir = id.cache_dir(Path::new("/cache"));
    assert_eq!(dir, Path::new("/cache/repos").join(id.to_hex()));
    assert_eq!(id.to_hex().len(), 64);
}

/// Discovery starts no process: it runs with an empty `PATH` in a child
/// process that inherits the fixture from the parent test.
#[test]
fn discovery_starts_no_git_process() {
    if let Ok(root) = std::env::var("VLIE_PROBE_ROOT") {
        let expected = std::env::var("VLIE_PROBE_EXPECT").unwrap();
        assert!(Command::new("git").arg("--version").status().is_err());
        assert_eq!(group(Path::new(&root)).to_hex(), expected);
        return;
    }
    let tmp = TempDir::new().unwrap();
    let main = tmp.path().join("main");
    init(&main);
    let linked = tmp.path().join("linked");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "other",
        ],
    );
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "discovery_starts_no_git_process"])
        .env("PATH", "")
        .env("VLIE_PROBE_ROOT", &linked)
        .env("VLIE_PROBE_EXPECT", group(&main).to_hex())
        .status()
        .unwrap();
    assert!(status.success());
}
