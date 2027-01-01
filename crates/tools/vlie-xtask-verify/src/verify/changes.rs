// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The paths a verification run checks: the worktree's own changes and the
//! commits `HEAD` adds to the main line.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// The references that name the main line: the local branch and its remote.
const MAIN_LINES: [&str; 2] = ["main", "origin/main"];

/// Combine committed, staged, unstaged, and untracked paths, including both
/// sides of renames so a move out of a checked directory still triggers it.
/// Committed changes are those since `base`, or by default since the newest
/// main-line commit `HEAD` contains ([`main_line_base`]). Without git, or
/// without a main line, the second value is `false` and every check runs.
pub fn changed_files(root: &Path, base: Option<&str>) -> Result<(Vec<String>, bool)> {
    let mut files = BTreeSet::new();
    let status = Command::new("git")
        .args(["status", "--porcelain=v1", "-z", "-uall"])
        .current_dir(root)
        .output();
    match status {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            for path in parse_porcelain_paths(&text) {
                files.insert(path);
            }
        }
        _ => return Ok((Vec::new(), false)),
    }

    let rev = match base {
        Some(base) => base.to_owned(),
        None => match main_line_base(root) {
            Some(rev) => rev,
            None => return Ok((files.into_iter().collect(), false)),
        },
    };
    let out = Command::new("git")
        .args([
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &format!("{rev}...HEAD"),
            "--",
        ])
        .current_dir(root)
        .output()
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
    let committed = String::from_utf8_lossy(&out.stdout);
    files.extend(committed.split_terminator('\0').map(str::to_owned));
    Ok((files.into_iter().collect(), true))
}

/// The diff of the Rust files the branch and the worktree change since `base`,
/// or since the main line, without context lines. A file Git doesn't track yet
/// counts as added. Empty when git can't tell.
pub fn rust_diff(root: &Path, base: Option<&str>) -> String {
    let since = match base {
        Some(base) => git_output(root, &["merge-base", base, "HEAD"]),
        None => main_line_base(root),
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
    let mut diff = git_output(root, &tracked).unwrap_or_default();
    let untracked = [
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        "*.rs",
    ];
    let untracked = git_output(root, &untracked).unwrap_or_default();
    for path in untracked.split_terminator('\0') {
        // A file that is gone by now has no lines.
        let text = std::fs::read(root.join(path)).unwrap_or_default();
        for line in String::from_utf8_lossy(&text).lines() {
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
fn main_line_base(root: &Path) -> Option<String> {
    MAIN_LINES
        .iter()
        .filter_map(|line| git_output(root, &["merge-base", line, "HEAD"]))
        .reduce(|kept, other| {
            if is_ancestor(root, &kept, &other) {
                other
            } else {
                kept
            }
        })
}

/// Whether `older` is an ancestor of `newer`, or the same commit.
fn is_ancestor(root: &Path, older: &str, newer: &str) -> bool {
    Command::new("git")
        .args(["merge-base", "--is-ancestor", older, newer])
        .current_dir(root)
        .status()
        .is_ok_and(|status| status.success())
}

/// The trimmed output of a git command that succeeded.
fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Parse workspace-relative paths from `git status --porcelain=v1 -z`.
pub fn parse_porcelain_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut records = text.split_terminator('\0');
    while let Some(record) = records.next() {
        if let Some(path) = record.get(3..) {
            out.push(path.to_owned());
            if record.as_bytes()[..2]
                .iter()
                .any(|status| matches!(status, b'R' | b'C'))
                && let Some(original) = records.next()
            {
                out.push(original.to_owned());
            }
        }
    }
    out
}

