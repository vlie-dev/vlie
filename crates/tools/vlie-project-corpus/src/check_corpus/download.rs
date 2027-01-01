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
fn sparse_patterns(model: Model) -> Option<Vec<String>> {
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
pub(crate) const REVISION_FILE: &str = ".vlie-corpus-ref";

/// `tests/.cache/check-corpus/<name>/`.
pub(crate) fn cache_dir(root: &Path, project: &Project) -> PathBuf {
    root.join("tests")
        .join(".cache")
        .join("check-corpus")
        .join(project.name)
}

/// What a project's cache directory holds against the commit it must hold.
#[derive(Debug, PartialEq, Eq)]
enum Snapshot {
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

fn snapshot(dir: &Path, commit: &str, patterns: Option<&[String]>) -> Snapshot {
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
fn head(dir: &Path) -> Option<String> {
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
pub(crate) fn ensure_downloaded(root: &Path, project: &Project) -> Result<PathBuf> {
    let dir = cache_dir(root, project);
    let repository = format!("https://github.com/{}", project.repo);
    ensure_snapshot(&dir, &repository, project.commit, project.model)?;
    Ok(dir)
}

/// Makes `dir` hold `commit` of the Git repository at `repository` unless it
/// already does, deleting a stale snapshot first.
fn ensure_snapshot(dir: &Path, repository: &str, commit: &str, model: Model) -> Result<()> {
    let patterns = sparse_patterns(model);
    match snapshot(dir, commit, patterns.as_deref()) {
        Snapshot::Current => return Ok(()),
        Snapshot::Missing => {}
        stale => {
            let held = match &stale {
                Snapshot::Archive => "an archive with no repository",
                Snapshot::OtherPaths => "a checkout of other paths",
                Snapshot::Stale(Some(found)) => found,
                _ => "an unrecorded revision",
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

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-8871: downloads use the workspace cache regardless of cwd.
    #[test]
    fn cache_dir_is_workspace_relative() {
        let root = super::super::workspace_root();
        let project = super::super::projects::all().next().unwrap();
        assert_eq!(
            cache_dir(&root, project),
            root.join("tests/.cache/check-corpus").join(project.name)
        );
    }

    #[test]
    fn download_reuses_a_snapshot_under_the_explicit_root() {
        let root = tempfile::tempdir().unwrap();
        let project = super::super::projects::all()
            .find(|project| matches!(project.model, Model::Sync))
            .unwrap();
        let dir = root
            .path()
            .join("tests/.cache/check-corpus")
            .join(project.name);
        checkout_at(&dir, project.commit);
        assert_eq!(cache_dir(root.path(), project), dir);
        assert_eq!(ensure_downloaded(root.path(), project).unwrap(), dir);
    }

    /// Makes `dir` an empty repository with `commit` checked out and recorded.
    fn checkout_at(dir: &Path, commit: &str) {
        fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q"]);
        fs::write(dir.join(".git/HEAD"), format!("{commit}\n")).unwrap();
        fs::write(dir.join(REVISION_FILE), format!("{commit}\n")).unwrap();
    }

    const COMMIT: &str = "a4d93f4f85517f90e632b795486d7102e933d7ff";

    #[test]
    fn a_checkout_recording_the_pinned_commit_is_current() {
        let dir = tempfile::tempdir().unwrap();
        checkout_at(dir.path(), COMMIT);
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Current);
    }

    /// BUG-0997: an archive an earlier harness extracted is checked out
    /// again, because it has no repository for the build to read.
    #[test]
    fn an_archive_of_the_pinned_commit_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(REVISION_FILE), format!("{COMMIT}\n")).unwrap();
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Archive);
    }

    #[test]
    fn a_missing_directory_is_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            snapshot(&dir.path().join("absent"), COMMIT, None),
            Snapshot::Missing
        );
    }

    /// REQ-9711: a snapshot of another commit is replaced, not compared.
    #[test]
    fn a_directory_recording_another_commit_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(REVISION_FILE), "master\n").unwrap();
        assert_eq!(
            snapshot(dir.path(), COMMIT, None),
            Snapshot::Stale(Some("master".to_string()))
        );
    }

    /// Runs `git` in `dir` and returns what it prints.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// Commits `files` into a new Git repository and returns its directory and
    /// commit hash.
    fn commit_repo(files: &[&str]) -> (tempfile::TempDir, String) {
        let upstream = tempfile::tempdir().unwrap();
        git(upstream.path(), &["init", "-q"]);
        for rel in files {
            let path = upstream.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
        }
        git(upstream.path(), &["add", "."]);
        git(
            upstream.path(),
            &[
                "-c",
                "user.name=corpus",
                "-c",
                "user.email=corpus@example.org",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                "pinned",
            ],
        );
        let commit = git(upstream.path(), &["rev-parse", "HEAD"]);
        (upstream, commit)
    }

    /// BUG-0997: a snapshot is a checkout of its commit, because a build can
    /// read its own repository: Hystrix's applies a plugin that runs `git`
    /// while it configures, and fails the sync where there is no repository.
    #[test]
    fn a_snapshot_is_a_git_checkout_of_its_commit() {
        let (upstream, commit) = commit_repo(&["build.gradle"]);

        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());
        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();

        assert!(dir.join("build.gradle").is_file());
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), commit);
        assert_eq!(snapshot(&dir, &commit, None), Snapshot::Current);
    }

    /// ADR-0860: a Maven or Gradle project keeps its whole repository; an
    /// OpenJDK tree keeps only the source directories its model compiles from.
    #[test]
    fn an_openjdk_snapshot_keeps_only_its_source_directories() {
        assert!(sparse_patterns(Model::Sync).is_none());

        let (modular_repo, modular_commit) = commit_repo(&[
            "Makefile",
            "src/java.base/share/classes/java/lang/Object.java",
            "test/jdk/java/lang/Foo.java",
            "make/jdk/src/classes/build/tools/Main.java",
            "make/CompileJavaModules.gmk",
            "make/modules/java.base/Java.gmk",
            "make/modules/java.base/Gensrc.gmk",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let modular = cache.path().join("openjdk-25");
        let repo_url = format!("file://{}", modular_repo.path().display());
        ensure_snapshot(
            &modular,
            &repo_url,
            &modular_commit,
            Model::OpenJdk { feature: 25 },
        )
        .unwrap();
        assert!(
            modular
                .join("src/java.base/share/classes/java/lang/Object.java")
                .is_file()
        );
        assert!(!modular.join("Makefile").exists());
        assert!(!modular.join("test/jdk/java/lang/Foo.java").exists());
        assert!(
            !modular
                .join("make/jdk/src/classes/build/tools/Main.java")
                .exists()
        );
        assert!(modular.join("make/modules/java.base/Java.gmk").is_file());
        assert!(!modular.join("make/modules/java.base/Gensrc.gmk").exists());
        assert!(!modular.join("make/CompileJavaModules.gmk").exists());

        let shared = cache.path().join("openjdk-11");
        ensure_snapshot(
            &shared,
            &repo_url,
            &modular_commit,
            Model::OpenJdk { feature: 11 },
        )
        .unwrap();
        assert!(shared.join("make/CompileJavaModules.gmk").is_file());
        assert!(!shared.join("make/modules/java.base/Java.gmk").exists());
        assert!(
            !shared
                .join("make/jdk/src/classes/build/tools/Main.java")
                .exists()
        );

        let (legacy_repo, legacy_commit) = commit_repo(&[
            "Makefile",
            "jdk/src/share/classes/java/lang/Object.java",
            "nashorn/src/jdk/nashorn/api/scripting/JSObject.java",
            "jdk/test/java/lang/Foo.java",
            "hotspot/agent/src/share/classes/A.java",
            "jdk/make/src/classes/build/tools/Main.java",
        ]);
        let legacy = cache.path().join("openjdk-8");
        let legacy_url = format!("file://{}", legacy_repo.path().display());
        ensure_snapshot(
            &legacy,
            &legacy_url,
            &legacy_commit,
            Model::OpenJdk { feature: 8 },
        )
        .unwrap();
        assert!(
            legacy
                .join("jdk/src/share/classes/java/lang/Object.java")
                .is_file()
        );
        assert!(
            legacy
                .join("nashorn/src/jdk/nashorn/api/scripting/JSObject.java")
                .is_file()
        );
        assert!(!legacy.join("Makefile").exists());
        assert!(!legacy.join("jdk/test/java/lang/Foo.java").exists());
        assert!(
            !legacy
                .join("hotspot/agent/src/share/classes/A.java")
                .exists()
        );
        assert!(
            !legacy
                .join("jdk/make/src/classes/build/tools/Main.java")
                .exists()
        );
    }

    /// A snapshot checked out before the model read a path it now reads is
    /// replaced, since its commit alone would leave the path missing.
    #[test]
    fn a_checkout_of_other_sparse_paths_is_replaced() {
        let (upstream, commit) = commit_repo(&[
            "src/java.base/share/classes/A.java",
            "make/CompileJavaModules.gmk",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("openjdk-11");
        let repo_url = format!("file://{}", upstream.path().display());
        let model = Model::OpenJdk { feature: 11 };
        ensure_snapshot(&dir, &repo_url, &commit, model).unwrap();
        let patterns = sparse_patterns(model);
        assert_eq!(
            snapshot(&dir, &commit, patterns.as_deref()),
            Snapshot::Current
        );

        git(&dir, &["sparse-checkout", "set", "--no-cone", "/src/"]);
        assert_eq!(
            snapshot(&dir, &commit, patterns.as_deref()),
            Snapshot::OtherPaths
        );
        ensure_snapshot(&dir, &repo_url, &commit, model).unwrap();
        assert!(dir.join("make/CompileJavaModules.gmk").is_file());
    }

    /// ADR-0861: `Model::SyncExcluding` keeps the Gradle build and sources while
    /// omitting intentionally invalid compiler `testData/` directories.
    #[test]
    fn sync_excluding_omits_excluded_testdata_directories() {
        let (upstream, commit) = commit_repo(&[
            "build.gradle.kts",
            "compiler/src/Main.kt",
            "compiler/testData/diagnostics/Bad.kt",
            "plugins/allopen/testData/diagnostics/Other.kt",
        ]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("kotlin");
        let repo_url = format!("file://{}", upstream.path().display());
        ensure_snapshot(
            &dir,
            &repo_url,
            &commit,
            Model::SyncExcluding(&["**/testData/"]),
        )
        .unwrap();
        assert!(dir.join("build.gradle.kts").is_file());
        assert!(dir.join("compiler/src/Main.kt").is_file());
        assert!(!dir.join("compiler/testData/diagnostics/Bad.kt").exists());
        assert!(
            !dir.join("plugins/allopen/testData/diagnostics/Other.kt")
                .exists()
        );
    }

    /// An extraction that stopped before writing its record names no commit.
    #[test]
    fn a_directory_without_a_record_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
        assert_eq!(snapshot(dir.path(), COMMIT, None), Snapshot::Stale(None));
    }

    /// REQ-9711: the commit a checkout holds decides, not only the record
    /// beside it, so one that was moved to another commit is replaced.
    #[test]
    fn a_checkout_moved_off_its_commit_is_replaced() {
        let (upstream, commit) = commit_repo(&["A.java"]);
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());
        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();
        let identity = [
            "-c",
            "user.name=corpus",
            "-c",
            "user.email=corpus@example.org",
            "-c",
            "commit.gpgsign=false",
        ];
        let empty = ["commit", "-q", "--allow-empty", "-m", "moved"];
        git(&dir, &[&identity[..], &empty[..]].concat());
        assert_ne!(git(&dir, &["rev-parse", "HEAD"]), commit);

        ensure_snapshot(&dir, &repository, &commit, Model::Sync).unwrap();
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), commit);
    }

    /// The files below `dir` with their content.
    fn contents(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        walkdir::WalkDir::new(dir)
            .into_iter()
            .map(Result::unwrap)
            .filter(|entry| entry.file_type().is_file())
            .map(|entry| (entry.path().to_owned(), fs::read(entry.path()).unwrap()))
            .collect()
    }

    /// REQ-9711: Git points its hooks at the caller's repository through the
    /// environment. A checkout prepared there goes into the cache and leaves
    /// that repository alone. The test runs itself again as the child that
    /// has the variable, so no other test sees it.
    #[test]
    fn a_checkout_leaves_the_repository_of_a_calling_hook_alone() {
        const TARGET: &str = "VLIE_CORPUS_TEST_CHECKOUT";
        if let Some(target) = std::env::var_os(TARGET) {
            let target = target.into_string().unwrap();
            let mut parts = target.split('\n');
            let mut next = || parts.next().unwrap();
            let (dir, repository, commit) = (next(), next(), next());
            ensure_snapshot(Path::new(dir), repository, commit, Model::Sync).unwrap();
            return;
        }
        let (upstream, commit) = commit_repo(&["A.java"]);
        let (caller, _) = commit_repo(&["Caller.java"]);
        let before = contents(caller.path());
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path().join("project");
        let repository = format!("file://{}", upstream.path().display());

        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "check_corpus::download::tests::a_checkout_leaves_the_repository_of_a_calling_hook_alone",
            ])
            .env(TARGET, format!("{}\n{repository}\n{commit}", dir.display()))
            .env("GIT_DIR", caller.path().join(".git"))
            .output()
            .unwrap();

        assert!(
            contents(caller.path()) == before,
            "the caller's repository changed"
        );
        assert!(child.status.success(), "{child:?}");
        assert_eq!(head(&dir).as_deref(), Some(commit.as_str()));
    }
}
