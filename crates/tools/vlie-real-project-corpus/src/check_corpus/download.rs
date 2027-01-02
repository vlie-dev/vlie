// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks one [`Project`]'s pinned commit out into
//! `tests/.cache/check-corpus/<name>/`, a gitignored cache directory.
//!
//! The snapshot is a Git checkout of the **whole** repository, not just the
//! scoped source directory `vlie check` runs against (see [`super::sync`]):
//! `vlie sync` needs the project's build files (`pom.xml`, `build.gradle`,
//! the Gradle or Maven wrapper) and every module they reference, and some
//! builds read their own repository while they configure, as Hystrix's
//! `nebula.plugin.info.scm.ScmInfoPlugin` runs `git` (BUG-0997). A shallow
//! fetch of the one commit costs about what its archive did.
//!
//! The snapshot records the commit it was checked out at in
//! [`REVISION_FILE`], written last. A directory whose record or whose `HEAD`
//! names another commit, or none, or that isn't a checkout, is replaced: it is
//! a different revision, a checkout that was interrupted, or an archive an
//! earlier harness extracted, and each would compare a baseline against the
//! wrong build. Git names each object by its hash and verifies what it
//! fetches, so the pinned commit is the download's checksum.

use anyhow::{Context, Result, bail};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::projects::{Model, Project};
use crate::checkout::git;

/// Git sparse-checkout patterns (`--no-cone`) for `model`, or `None` when the
/// whole repository is checked out. A Maven or Gradle project keeps everything
/// its build may read (except any excluded test-data trees, as for
/// the Kotlin repository under ADR-0861), and an OpenJDK tree keeps only the
/// source directories its model compiles from (ADR-0860) and the make files
/// holding its modules' options and exclusions.
pub fn sparse_patterns(model: Model) -> Option<Vec<String>> {
    match model {
        Model::Sync => None,
        Model::SyncExcluding(excludes) => {
            let mut patterns = Vec::with_capacity(1 + excludes.len());
            patterns.push("/*".to_string());
            patterns.extend(excludes.iter().map(|pattern| format!("!{pattern}")));
            Some(patterns)
        }
        Model::OpenJdk { feature } => Some(
            super::openjdk::source_dirs(feature)
                .into_iter()
                .map(|dir| format!("/{dir}/"))
                .chain(super::openjdk::make_files(feature).map(|files| format!("/{files}")))
                .collect(),
        ),
    }
}

/// The file in a snapshot naming the commit it was extracted from. The result
/// cache keys on it too, as the snapshot's identity.
pub const REVISION_FILE: &str = ".vlie-corpus-ref";

/// `tests/.cache/check-corpus/<name>/`.
pub fn cache_dir(root: &Path, project: &Project) -> PathBuf {
    root.join("tests")
        .join(".cache")
        .join("check-corpus")
        .join(project.name)
}

/// What a project's cache directory holds against the commit it must hold.
#[derive(Debug, PartialEq, Eq)]
pub enum Snapshot {
    /// The pinned commit, fully extracted.
    Current,
    /// Nothing yet.
    Missing,
    /// Another commit, or a checkout that never finished. Holds the commit
    /// recorded or checked out, when there is one.
    Stale(Option<String>),
    /// The pinned commit, checked out with other sparse paths.
    OtherPaths,
    /// The pinned commit extracted from its archive, with no repository.
    Archive,
}

pub fn snapshot(dir: &Path, commit: &str, patterns: Option<&[String]>) -> Snapshot {
    if !dir.is_dir() {
        return Snapshot::Missing;
    }
    match fs::read_to_string(dir.join(REVISION_FILE)) {
        Ok(text) if text.trim() == commit && dir.join(".git").is_dir() => {
            let head = head(dir);
            if head.as_deref() != Some(commit) {
                Snapshot::Stale(head)
            } else if patterns.is_none_or(|patterns| holds_patterns(dir, patterns)) {
                Snapshot::Current
            } else {
                Snapshot::OtherPaths
            }
        }
        Ok(text) if text.trim() == commit => Snapshot::Archive,
        Ok(text) => Snapshot::Stale(Some(text.trim().to_string())),
        Err(_) => Snapshot::Stale(None),
    }
}

/// The commit checked out in `dir`, read from its own repository and never
/// from one around it.
pub fn head(dir: &Path) -> Option<String> {
    let output = Command::new("git")
        .args(["--git-dir", ".git", "rev-parse", "--verify", "HEAD"])
        .current_dir(dir)
        .output()
        .ok()?;
    let commit = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !commit.is_empty()).then_some(commit)
}

/// Whether the sparse checkout in `dir` is of exactly `patterns`.
fn holds_patterns(dir: &Path, patterns: &[String]) -> bool {
    fs::read_to_string(dir.join(".git/info/sparse-checkout"))
        .is_ok_and(|held| held.lines().eq(patterns.iter().map(String::as_str)))
}

/// Downloads `project` into its cache directory unless it already holds the
/// pinned commit, and returns that directory. A stale snapshot, with whatever
/// a sync or build wrote into it, is deleted first.
pub fn ensure_downloaded(root: &Path, project: &Project) -> Result<PathBuf> {
    let dir = cache_dir(root, project);
    let repository = format!("https://github.com/{}", project.repo);
    ensure_snapshot(&dir, &repository, project.commit, project.model)?;
    Ok(dir)
}

/// Makes `dir` hold `commit` of the Git repository at `repository` unless it
/// already does, deleting a stale snapshot first.
pub fn ensure_snapshot(dir: &Path, repository: &str, commit: &str, model: Model) -> Result<()> {
    let patterns = sparse_patterns(model);
    match snapshot(dir, commit, patterns.as_deref()) {
        Snapshot::Current => return Ok(()),
        Snapshot::Missing => {}
        stale => {
            let held = match &stale {
                Snapshot::Archive => "an archive with no repository",
                Snapshot::OtherPaths => "a checkout of other paths",
                Snapshot::Stale(Some(found)) => found,
                Snapshot::Stale(None) | Snapshot::Current | Snapshot::Missing => {
                    "an unrecorded revision"
                }
            };
            let _ = writeln!(
                std::io::stdout(),
                "{} holds {held} instead of a checkout of {commit}; replacing it",
                dir.display()
            );
            fs::remove_dir_all(dir).with_context(|| format!("removing {}", dir.display()))?;
        }
    }

    let _ = writeln!(std::io::stdout(), "Fetching {commit} of {repository}...");
    fs::create_dir_all(dir)?;
    git(dir, &["init", "--quiet"])?;
    git(dir, &["remote", "add", "origin", repository])?;
    if let Some(patterns) = &patterns {
        git(dir, &["sparse-checkout", "init", "--no-cone"])?;
        let mut args = vec!["sparse-checkout", "set", "--no-cone"];
        args.extend(patterns.iter().map(String::as_str));
        git(dir, &args)?;
    }
    let partial_clone = patterns.is_some()
        && (repository.starts_with("https://") || repository.starts_with("http://"));
    if partial_clone {
        git(
            dir,
            &[
                "fetch",
                "--quiet",
                "--depth",
                "1",
                "--filter=blob:none",
                "origin",
                commit,
            ],
        )?;
    } else {
        git(dir, &["fetch", "--quiet", "--depth", "1", "origin", commit])?;
    }
    git(dir, &["checkout", "--quiet", "--detach", "FETCH_HEAD"])?;
    let found = head(dir);
    if found.as_deref() != Some(commit) {
        bail!(
            "{repository} gave {} for the pinned commit {commit}",
            found.as_deref().unwrap_or("no commit")
        );
    }

    // Last, so only a finished checkout claims the commit.
    fs::write(dir.join(REVISION_FILE), format!("{commit}\n"))?;
    let _ = writeln!(std::io::stdout(), "Checked out {repository} at {commit}");
    Ok(())
}
