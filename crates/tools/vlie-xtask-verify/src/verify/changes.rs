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
pub(super) fn changed_files(root: &Path, base: Option<&str>) -> Result<(Vec<String>, bool)> {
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
pub(super) fn rust_diff(root: &Path, base: Option<&str>) -> String {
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
fn parse_porcelain_paths(text: &str) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A throwaway repository, isolated from the developer's git settings.
    struct Repo {
        path: PathBuf,
    }

    impl Repo {
        fn new(name: &str, branch: &str) -> Repo {
            let path =
                std::env::temp_dir().join(format!("vlie-verify-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            let repo = Repo { path };
            repo.git(&["init", "-q", "-b", branch]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .args([
                    "-c",
                    "user.name=Vlie",
                    "-c",
                    "user.email=vlie@example.invalid",
                ])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                // Git also accepts configuration inherited from its caller.
                // Synthetic commits must not depend on the caller's signing key.
                .env_remove("GIT_CONFIG_COUNT")
                .env_remove("GIT_CONFIG_PARAMETERS")
                .current_dir(&self.path)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        }

        /// Commit a new file named `name` and return the commit.
        fn commit(&self, name: &str) -> String {
            std::fs::write(self.path.join(name), name).unwrap();
            self.git(&["add", name]);
            self.git(&["commit", "-q", "-m", name]);
            self.git(&["rev-parse", "HEAD"])
        }

        fn changed(&self, base: Option<&str>) -> (Vec<String>, bool) {
            changed_files(&self.path, base).unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn a_stale_local_main_does_not_count_work_merged_since() {
        let repo = Repo::new("stale-main", "main");
        let old = repo.commit("old.txt");
        let merged = repo.commit("merged.txt");
        repo.git(&["update-ref", "refs/remotes/origin/main", &merged]);
        repo.git(&["checkout", "-q", "-b", "topic"]);
        repo.git(&["branch", "-f", "main", &old]);
        repo.commit("topic.txt");

        assert_eq!(repo.changed(None), (vec!["topic.txt".to_owned()], true));
        assert_eq!(
            repo.changed(Some("main")),
            (vec!["merged.txt".to_owned(), "topic.txt".to_owned()], true),
            "an explicit base is taken as given"
        );
    }

    #[test]
    fn a_local_main_ahead_of_its_remote_wins() {
        let repo = Repo::new("main-ahead", "main");
        let pushed = repo.commit("pushed.txt");
        repo.git(&["update-ref", "refs/remotes/origin/main", &pushed]);
        repo.commit("local.txt");
        repo.git(&["checkout", "-q", "-b", "topic"]);
        repo.commit("topic.txt");

        assert_eq!(repo.changed(None), (vec!["topic.txt".to_owned()], true));
    }

    #[test]
    fn fixture_repositories_ignore_inherited_git_configuration() {
        // Run a commit-building regression in a child so injecting Git
        // configuration cannot affect other tests running in this process.
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verify::changes::tests::a_local_main_ahead_of_its_remote_wins",
            ])
            .env("GIT_CONFIG_COUNT", "3")
            .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
            .env("GIT_CONFIG_VALUE_0", "true")
            .env("GIT_CONFIG_KEY_1", "gpg.format")
            .env("GIT_CONFIG_VALUE_1", "ssh")
            .env("GIT_CONFIG_KEY_2", "user.signingkey")
            .env("GIT_CONFIG_VALUE_2", "missing-fixture-signing-key")
            .env(
                "GIT_CONFIG_PARAMETERS",
                "'commit.gpgsign'='true' 'gpg.format'='ssh' 'user.signingkey'='missing-fixture-signing-key'",
            )
            .output()
            .unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "fixture test with inherited signing configuration: {out:?}"
        );
    }

    /// The words of the diff pick the fixtures of the diagnostics it names,
    /// and new code is the likeliest to name one.
    #[test]
    fn the_diff_holds_the_lines_of_a_new_untracked_file() {
        let repo = Repo::new("untracked", "main");
        let base = repo.commit("lib.rs");
        std::fs::write(repo.path.join("new rule.rs"), "a\nArrayRequired\n").unwrap();
        std::fs::write(repo.path.join("notes.txt"), "K17001\n").unwrap();
        for since in [None, Some(base.as_str())] {
            let diff = rust_diff(&repo.path, since);
            assert!(diff.lines().any(|line| line == "+ArrayRequired"), "{diff}");
            assert!(!diff.contains("K17001"), "{diff}");
        }
    }

    #[test]
    fn without_a_main_line_every_check_runs() {
        let repo = Repo::new("no-main", "trunk");
        repo.commit("only.txt");
        std::fs::write(repo.path.join("new.txt"), "new").unwrap();

        assert_eq!(repo.changed(None), (vec!["new.txt".to_owned()], false));
        assert!(
            changed_files(&repo.path, Some("main")).is_err(),
            "an explicit base that does not resolve is an error"
        );
    }

    #[test]
    fn parses_git_porcelain_including_renames() {
        let sample = " M crates/syntax/vlie-parse-queries/src/lib.rs\0R  crates/tools/vlie-xtask/src/new.rs\0old.rs\0?? a -> README.md\0";
        assert_eq!(
            parse_porcelain_paths(sample),
            vec![
                "crates/syntax/vlie-parse-queries/src/lib.rs".to_owned(),
                "crates/tools/vlie-xtask/src/new.rs".to_owned(),
                "old.rs".to_owned(),
                "a -> README.md".to_owned(),
            ]
        );
    }
}
