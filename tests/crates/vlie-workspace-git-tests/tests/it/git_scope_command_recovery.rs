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
    if let Some(reader) = child_reader() {
        let changes = reader.changes(GitChangeScope::WorkingTree).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, Path::new("inside.java"));
        return;
    }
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
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "git_scope_command_recovery::configuration_changes_and_nested_scope",
        ])
        .env(CHILD_ROOT, &nested)
        .env(CHILD_CONFIG, repo.config.path())
        .env("GIT_CEILING_DIRECTORIES", repo.root.path())
        .env("GIT_DIR", nested.join("nonexistent-git-directory"))
        .env("GIT_INDEX_FILE", nested.join("nonexistent-index"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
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
        assert!(matches!(
            reader.changes(GitChangeScope::WorkingTree),
            Err(GitFallback::GitFailed(message)) if message == "fixture git error"
        ));
        return;
    }
    let repo = Repo::new();
    let bin = tempfile::tempdir().unwrap();
    use std::io::Write as _;
    let oid = "0123456789012345678901234567890123456789";
    let mut status =
        std::io::BufWriter::new(std::fs::File::create(repo.root.path().join("status")).unwrap());
    write!(status, "# branch.oid {oid}\0").unwrap();
    for index in 0..100_000 {
        write!(
            status,
            "1 .M N... 100644 100644 100644 {oid} {oid} F{index}.java\0"
        )
        .unwrap();
    }
    status.flush().unwrap();
    vlie_test_support::write_executable(
        bin.path().join("git"),
        concat!(
            "#!/bin/sh\n",
            r#"case " $* " in"#,
            "\n",
            "  *' status '*) /bin/cat status ;;\n",
            "  *) printf 'fixture git error\\n' >&2; exit 1 ;;\n",
            "esac\n"
        ),
    )
    .unwrap();
    isolated_git(
        &repo,
        "git_scope_command_recovery::batch_failure_preserves_git_error_when_input_pipe_closes",
        bin.path(),
    );
}

#[test]
fn shared_process_mock_exercises_status_and_batch_protocol_without_git() {
    use std::ffi::OsString;
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;
    use vlie_workspace_git::{GitChange, GitChangeKind};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for dir in [".git/objects", ".git/refs"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let mock = MockProcessRunner::new();
    let args = |tail: &[&str]| {
        let mut args: Vec<OsString> = [
            "-c",
            "core.fsmonitor=false",
            "--no-optional-locks",
            "--work-tree",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        args.push(root.as_os_str().to_os_string());
        args.extend(tail.iter().copied().map(OsString::from));
        args
    };
    let status_args = args(&[
        "-c",
        "status.renames=true",
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--untracked-files=all",
        "--renames",
        "--ignore-submodules=all",
        "--",
        ".",
    ]);
    let batch_args = args(&["cat-file", "--batch"]);
    let oid = "0123456789012345678901234567890123456789";
    let success = |stdout: Vec<u8>| ProcessOutput {
        success: true,
        code: Some(0),
        stdout,
        stderr: Vec::new(),
    };
    let status = format!(
        concat!(
            "# branch.oid {oid}\0",
            "1 M. N... 100644 100644 100644 {oid} {oid} Example.java\0",
            "? New.kt\0"
        ),
        oid = oid
    );
    mock.script_args("git", status_args.clone(), success(status.into_bytes()));
    mock.script_args(
        "git",
        batch_args.clone(),
        success(format!("{oid} blob 9\noriginal\n\n").into_bytes()),
    );
    let scope = GitScope::open_with_runner(&root, |_| true, &mock).unwrap();
    assert_eq!(
        scope.changes(GitChangeScope::WorkingTree).unwrap(),
        [
            GitChange {
                path: "Example.java".into(),
                kind: GitChangeKind::Modified,
                head: Some(b"original\n".to_vec())
            },
            GitChange {
                path: "New.kt".into(),
                kind: GitChangeKind::Added,
                head: None
            },
        ]
    );
    assert_eq!(scope.changes(GitChangeScope::Staged).unwrap().len(), 1);
    assert_eq!(
        mock.recorded_inputs(),
        vec![format!("{oid}\n").into_bytes(); 2]
    );
    for output in [
        format!("{oid} missing\n"),
        format!("{oid} blob 99\nshort\n"),
        format!("{oid} blob 1\na!"),
        format!("{oid} blob 1\na\nextra"),
    ] {
        mock.script_args("git", batch_args.clone(), success(output.into_bytes()));
        assert!(matches!(
            scope.changes(GitChangeScope::WorkingTree),
            Err(GitFallback::GitFailed(_))
        ));
    }
    for output in [
        format!("# branch.oid {oid}"),
        format!("# branch.oid {oid}\0? ../Outside.java\0"),
        "# branch.oid invalid\0? New.kt\0".to_owned(),
    ] {
        mock.script_args("git", status_args.clone(), success(output.into_bytes()));
        assert!(matches!(
            scope.changes(GitChangeScope::WorkingTree),
            Err(GitFallback::GitFailed(_))
        ));
    }
}
