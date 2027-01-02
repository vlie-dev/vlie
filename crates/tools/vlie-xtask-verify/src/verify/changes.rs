// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths a verification run checks: the worktree's own changes and the
//! commits `HEAD` adds to the main line.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};

use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};

/// The references that name the main line: the local branch and its remote.
const MAIN_LINES: [&str; 2] = ["main", "origin/main"];

/// Combine committed, staged, unstaged, and untracked paths, including both
/// sides of renames so a move out of a checked directory still triggers it.
/// Committed changes are those since `base`, or by default since the newest
/// main-line commit `HEAD` contains (`main_line_base`). Without git, or
/// without a main line, the second value is `false` and every check runs.
///
/// # Errors
/// Reports a failure comparing an explicit base with HEAD.
pub fn changed_files(root: &Path, base: Option<&str>) -> Result<(Vec<String>, bool)> {
    changed_files_with(base, |args| git(root, args))
}

/// Classifies Git's status and committed changes through a process boundary.
/// An unreadable or non-UTF-8 path makes the scope unavailable, so verification
/// cannot silently miss a file.
///
/// # Errors
/// Returns an error when an explicit base cannot be compared with HEAD.
pub fn changed_files_with(
    base: Option<&str>,
    mut git: impl FnMut(&[&str]) -> std::io::Result<Output>,
) -> Result<(Vec<String>, bool)> {
    let status = git(&["status", "--porcelain=v1", "-z", "-uall"]);
    let mut files: BTreeSet<String> = match status {
        Ok(out) if out.status.success() => match String::from_utf8(out.stdout) {
            Ok(text) => parse_porcelain_paths(&text).into_iter().collect(),
            Err(_) => return Ok((Vec::new(), false)),
        },
        _ => return Ok((Vec::new(), false)),
    };
    let rev = match base {
        Some(base) => base.to_owned(),
        None => match main_line_base(&mut git) {
            Some(rev) => rev,
            None => return Ok((files.into_iter().collect(), false)),
        },
    };
    let out = git(&[
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        &format!("{rev}...HEAD"),
        "--",
    ])
    .context("reading committed changes")?;
    if !out.status.success() {
        if base.is_none() {
            return Ok((files.into_iter().collect(), false));
        }
        bail!(
            "cannot compare {rev} with HEAD: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let Ok(committed) = String::from_utf8(out.stdout) else {
        return Ok((files.into_iter().collect(), false));
    };
    files.extend(committed.split_terminator('\0').map(str::to_owned));
    Ok((files.into_iter().collect(), true))
}

/// The diff of the Rust files the branch and the worktree change since `base`,
/// or since the main line, without context lines. A file Git doesn't track yet
/// counts as added. Empty when git can't tell.
pub fn rust_diff(root: &Path, base: Option<&str>) -> String {
    rust_diff_with(root, base, &OsFiles, |args| git(root, args))
}

/// Builds the Rust diff from Git outputs and the worktree's untracked text.
/// Preserves whitespace in NUL-delimited paths, including leading spaces in
/// the first untracked file's name.
pub fn rust_diff_with(
    root: &Path,
    base: Option<&str>,
    fs: &impl FileSystem,
    mut git: impl FnMut(&[&str]) -> std::io::Result<Output>,
) -> String {
    let since = match base {
        Some(base) => revision(&mut git, &["merge-base", base, "HEAD"]),
        None => main_line_base(&mut git),
    };
    let Some(rev) = since else {
        return String::new();
    };
    let tracked = [
        "diff",
        "--unified=0",
        "--no-ext-diff",
        "--no-color",
        &rev,
        "--",
        "*.rs",
    ];
    let mut diff = output(&mut git, &tracked).unwrap_or_default();
    let untracked = [
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        "*.rs",
    ];
    let untracked = output(&mut git, &untracked).unwrap_or_default();
    for path in untracked.split_terminator('\0') {
        // A file that is gone by now has no lines.
        let bytes = fs.read_bytes(&root.join(path)).unwrap_or_default();
        for line in String::from_utf8_lossy(&bytes).lines() {
            diff.push_str("\n+");
            diff.push_str(line);
        }
    }
    diff
}

/// The newest main-line commit `HEAD` contains: of `HEAD`'s merge bases with
/// `main` and `origin/main`, the one descending from the other. A branch
/// rebased onto `origin/main` past a local `main` that was never updated
/// then counts only its own commits, not the work merged in between, and a
/// local `main` ahead of its remote still wins. Merge bases on diverged
/// lines keep the local branch's, which counts more as changed.
fn main_line_base(git: &mut impl FnMut(&[&str]) -> std::io::Result<Output>) -> Option<String> {
    let mut kept: Option<String> = None;
    for line in MAIN_LINES {
        let Some(other) = revision(git, &["merge-base", line, "HEAD"]) else {
            continue;
        };
        if kept.as_deref().is_none_or(|kept| {
            git(&["merge-base", "--is-ancestor", kept, &other])
                .is_ok_and(|out| out.status.success())
        }) {
            kept = Some(other);
        }
    }
    kept
}

pub(super) fn git(root: &Path, args: &[&str]) -> std::io::Result<Output> {
    Command::new("git").args(args).current_dir(root).output()
}

fn output(
    git: &mut impl FnMut(&[&str]) -> std::io::Result<Output>,
    args: &[&str],
) -> Option<String> {
    let output = git(args).ok()?;
    if output.status.success() {
        String::from_utf8(output.stdout).ok()
    } else {
        None
    }
}

fn revision(
    git: &mut impl FnMut(&[&str]) -> std::io::Result<Output>,
    args: &[&str],
) -> Option<String> {
    let value = output(git, args)?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Parse workspace-relative paths from `git status --porcelain=v1 -z`.
pub fn parse_porcelain_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut records = text.split_terminator('\0');
    while let Some(record) = records.next() {
        if let Some(path) = record.get(3..).filter(|path| !path.is_empty()) {
            out.push(path.to_owned());
            if record.as_bytes()[..2]
                .iter()
                .any(|status| matches!(status, b'R' | b'C'))
                && let Some(original) = records.next().filter(|path| !path.is_empty())
            {
                out.push(original.to_owned());
            }
        }
    }
    out
}
