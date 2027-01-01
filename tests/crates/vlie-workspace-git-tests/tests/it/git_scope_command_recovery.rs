// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;
use vlie_workspace_git::{GitChangeScope, GitFallback, GitScope};

struct Repo {
    root: tempfile::TempDir,
    config: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            root: tempfile::tempdir().unwrap(),
            config: tempfile::tempdir().unwrap(),
        };
        repo.git(&["init", "-b", "main"]);
        vlie_project_model::trust_workspace_in(repo.root.path(), Some(repo.config.path())).unwrap();
        repo
    }

    fn git_output(&self, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .current_dir(self.root.path())
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) {
        let output = self.git_output(args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn write(&self, path: impl AsRef<Path>, content: &str) {
        std::fs::write(self.root.path().join(path), content).unwrap();
    }

    fn commit(&self) {
        self.git(&["add", "."]);
        self.git(&["commit", "--no-gpg-sign", "-m", "fixture"]);
    }

    fn reader(&self) -> GitScope {
        GitScope::open(self.root.path(), |root| {
            vlie_project_model::is_workspace_trusted_in(root, Some(self.config.path()))
        })
        .unwrap()
    }
}

const CHILD_ROOT: &str = "VLIE_GIT_COMMAND_RECOVERY_ROOT";
const CHILD_CONFIG: &str = "VLIE_GIT_COMMAND_RECOVERY_CONFIG";

fn child_reader() -> Option<GitScope> {
    let root = PathBuf::from(std::env::var_os(CHILD_ROOT)?);
    let config = PathBuf::from(std::env::var_os(CHILD_CONFIG).unwrap());
    Some(
        GitScope::open(&root, |root| {
            vlie_project_model::is_workspace_trusted_in(root, Some(&config))
        })
        .unwrap(),
    )
}

/// The child executes the normal Git search against a private PATH, so no
/// other test or the developer's environment sees the missing or failing Git.
fn isolated_git(repo: &Repo, test: &str, path: &Path) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_ROOT, repo.root.path())
        .env(CHILD_CONFIG, repo.config.path())
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

#[test]
fn raw_head_and_git_failure() {
    if let Some(reader) = child_reader() {
        assert!(matches!(
            reader.changes(GitChangeScope::WorkingTree),
            Err(GitFallback::MissingGit)
        ));
        return;
    }
    let repo = Repo::new();
    repo.write("Example.java", "original\n");
    repo.commit();
    repo.write(".gitattributes", "*.java filter=fixture\n");
    repo.git(&["config", "filter.fixture.smudge", "echo converted"]);
    repo.write("Example.java", "modified\n");
    let reader = repo.reader();
    let changes = reader.changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(changes[0].head.as_deref(), Some(b"original\n".as_slice()));
    assert!(matches!(
        reader.changed_since("missing-ref"),
        Err(GitFallback::GitFailed(_))
    ));
    let empty_path = tempfile::tempdir().unwrap();
    isolated_git(
        &repo,
        "git_scope_command_recovery::raw_head_and_git_failure",
        empty_path.path(),
    );
}

#[test]
fn configuration_changes_and_nested_scope() {
    let repo = Repo::new();
    let nested = repo.root.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    repo.write("outside.kt", "old outside");
    repo.write("nested/inside.java", "old inside");
    repo.commit();
    repo.write("outside.kt", "changed outside");
    repo.write("nested/inside.java", "changed inside");
    vlie_project_model::trust_workspace_in(&nested, Some(repo.config.path())).unwrap();
    let scoped = GitScope::open(&nested, |root| {
        vlie_project_model::is_workspace_trusted_in(root, Some(repo.config.path()))
    })
    .unwrap();
    let changes = scoped.changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, Path::new("inside.java"));
    assert!(
        scoped
            .command()
            .get_envs()
            .any(|(key, value)| { key == "GIT_CEILING_DIRECTORIES" && value.is_none() })
    );
    for input in [
        ".vlie.toml",
        ".vlie/project.json",
        "pom.xml",
        "custom.gradle",
        "custom.gradle.kts",
    ] {
        std::fs::create_dir_all(repo.root.path().join(".vlie")).unwrap();
        repo.write(input, "changed input");
        for scope in [GitChangeScope::WorkingTree, GitChangeScope::Staged] {
            let result = repo.reader().changes(scope);
            assert!(matches!(
                result,
                Err(GitFallback::BuildInputChanged(path)) if path == Path::new(input)
            ));
        }
        std::fs::remove_file(repo.root.path().join(input)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn batch_failure_preserves_git_error_when_input_pipe_closes() {
    if let Some(reader) = child_reader() {
        let oid = "0123456789012345678901234567890123456789";
        assert!(matches!(
            reader.head_blobs(std::iter::repeat_n(oid, 100_000)),
            Err(GitFallback::GitFailed(message)) if message == "fixture git error"
        ));
        return;
    }
    let repo = Repo::new();
    let bin = tempfile::tempdir().unwrap();
    vlie_test_support::write_executable(
        &bin.path().join("git"),
        "#!/bin/sh\nprintf 'fixture git error\\n' >&2\nexit 1\n",
    )
    .unwrap();
    isolated_git(
        &repo,
        "git_scope_command_recovery::batch_failure_preserves_git_error_when_input_pipe_closes",
        bin.path(),
    );
}
