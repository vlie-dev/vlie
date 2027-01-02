// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sets `VLIE_BUILD_ID` in the root `vlie` package. Both executables get their
//! build identity from the `vlie` library (`REQ-0768`). The format is
//! `<version>+<commit>.<profile>.store<format>`.
//!
//! The commit comes from `VLIE_BUILD_COMMIT` when set, else from the Git
//! checkout. With neither, the build fails: two different source snapshots
//! must never share an identity.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

#[path = "src/build_identity.rs"]
mod build_identity;

#[path = "crates/base/vlie-store/src/format_version.rs"]
mod format_version;

/// Names the revision of a source tree that isn't a Git checkout.
const COMMIT_VAR: &str = "VLIE_BUILD_COMMIT";

fn main() -> ExitCode {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/build_identity.rs");
    println!("cargo:rerun-if-env-changed={COMMIT_VAR}");
    println!("cargo:rerun-if-env-changed=VLIE_TEST_UPGRADE_BUILD");
    println!("cargo:rustc-check-cfg=cfg(vlie_test_upgrade_build)");
    if option_env!("VLIE_TEST_UPGRADE_BUILD").is_some() {
        println!("cargo:rustc-cfg=vlie_test_upgrade_build");
    }
    let stated = std::env::var(COMMIT_VAR).ok();
    let Some(commit) = build_identity::stated_commit(stated.as_deref()).or_else(checked_out_commit)
    else {
        println!(
            "cargo:warning=no source revision: build in a Git checkout, \
             or set {COMMIT_VAR} to the revision of this source tree"
        );
        return ExitCode::FAILURE;
    };
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let profile = std::env::var_os("OUT_DIR")
        .as_deref()
        .and_then(|out| build_identity::profile(Path::new(out)))
        .unwrap_or_else(|| "unknown".to_owned());
    let format = format_version::STORE_FORMAT_VERSION;
    println!("cargo:rustc-env={COMMIT_VAR}={commit}");
    println!("cargo:rustc-env=VLIE_BUILD_ID={version}+{commit}.{profile}.store{format}");
    ExitCode::SUCCESS
}

/// The commit of `HEAD`, after telling Cargo which files move when it does.
fn checked_out_commit() -> Option<String> {
    checked_out_commit_via_git().or_else(checked_out_commit_from_git_dir)
}

fn checked_out_commit_via_git() -> Option<String> {
    let commit = git(&["rev-parse", "HEAD"])?;
    // `HEAD` changes on a checkout. On a branch it only names a ref, and a
    // commit moves the ref: a loose file, or a line of `packed-refs`. A ref
    // that is packed has no file yet, so its directory is watched for the one
    // the next commit writes. A `reftable` repository keeps both elsewhere.
    watch_git_path("HEAD");
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        if let Some(path) = git_path(&branch) {
            watch_existing_ancestor(&path);
        }
        watch_git_path("packed-refs");
    }
    watch_git_path("reftable");
    Some(commit)
}

/// Reads `HEAD` directly from `.git` (or a linked worktree's `gitdir`) when
/// invoking `git` fails, e.g. under shared-repository contention or missing
/// `safe.directory` configuration.
fn checked_out_commit_from_git_dir() -> Option<String> {
    let start = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())?;
    let git_dir = std::env::var_os("GIT_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let ceilings: Vec<PathBuf> = std::env::var_os("GIT_CEILING_DIRECTORIES")
        .map(|raw| std::env::split_paths(&raw).collect())
        .unwrap_or_default();
    let revision = build_identity::repository_revision(&start, git_dir.as_deref(), &ceilings)?;
    for path in revision.watch_paths {
        watch_if_exists(&path);
    }
    Some(revision.commit)
}

fn watch_if_exists(path: &Path) {
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn watch_existing_ancestor(path: &Path) {
    if let Some(existing) = path.ancestors().find(|ancestor| ancestor.exists()) {
        println!("cargo:rerun-if-changed={}", existing.display());
    }
}

fn git_path(name: &str) -> Option<PathBuf> {
    git(&["rev-parse", "--git-path", name]).map(PathBuf::from)
}

/// Reruns the script when the repository's `name` changes. A missing path
/// would rerun it on every build, so only a real one is named.
fn watch_git_path(name: &str) {
    if let Some(path) = git_path(name).filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

/// The first line `git` prints for `args` in the package's directory, or
/// `None` outside a repository.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let line = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !line.is_empty()).then_some(line)
}
