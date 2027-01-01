// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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

fn expected(path: &str, kind: GitChangeKind, head: Option<&str>) -> GitChange {
    GitChange {
        path: PathBuf::from(path),
        kind,
        head: head.map(|text| text.as_bytes().to_vec()),
    }
}

#[test]
fn working_tree_and_index_changes() {
    let repo = Repo::new();
    repo.write("modified.java", "old");
    repo.write("deleted.kt", "old deleted");
    repo.write("before.kt", "old renamed");
    repo.write(".gitignore", "ignored.kt\n");
    repo.commit();
    repo.write("modified.java", "new");
    repo.write("added.java", "added");
    repo.git(&["add", "added.java"]);
    repo.git(&["mv", "before.kt", "after space.kt"]);
    std::fs::remove_file(repo.root.path().join("deleted.kt")).unwrap();
    repo.write("untracked file.kt", "untracked");
    repo.write("ignored.kt", "ignored");
    let reader = repo.reader();
    let changes = reader.changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(changes.len(), 5);
    let find = |name: &str| changes.iter().find(|c| c.path == Path::new(name)).unwrap();
    assert_eq!(
        find("modified.java").head.as_deref(),
        Some(b"old".as_slice())
    );
    assert_eq!(find("deleted.kt").kind, GitChangeKind::Deleted);
    assert_eq!(find("added.java").kind, GitChangeKind::Added);
    assert_eq!(find("untracked file.kt").head, None);
    let rename = find("after space.kt");
    assert_eq!(
        rename.kind,
        GitChangeKind::Renamed(PathBuf::from("before.kt"))
    );
    assert_eq!(rename.head.as_deref(), Some(b"old renamed".as_slice()));
    assert_eq!(
        reader.changes(GitChangeScope::Staged).unwrap(),
        vec![
            expected("added.java", GitChangeKind::Added, None),
            expected(
                "after space.kt",
                GitChangeKind::Renamed(PathBuf::from("before.kt")),
                Some("old renamed")
            ),
        ]
    );
}

#[cfg(unix)]
#[test]
fn native_path_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let repo = Repo::new();
    let path = Path::new(std::ffi::OsStr::from_bytes(b"not-utf8-\xff\n\".kt"));
    repo.write(path, "head");
    repo.commit();
    repo.write(path, "changed");
    let changes = repo.reader().changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(changes[0].path, path);
    assert_eq!(changes[0].head.as_deref(), Some(b"head".as_slice()));
}

#[test]
fn fallbacks_and_merge_base() {
    let repo = Repo::new();
    assert!(matches!(
        GitScope::open(repo.root.path(), |_| false),
        Err(GitFallback::Untrusted)
    ));
    assert!(matches!(
        repo.reader().changes(GitChangeScope::WorkingTree),
        Err(GitFallback::UnbornHead)
    ));
    assert!(matches!(
        repo.reader().changed_since("main"),
        Err(GitFallback::UnbornHead)
    ));
    let outside = tempfile::tempdir().unwrap();
    assert!(matches!(
        GitScope::open(outside.path(), |_| true),
        Err(GitFallback::NotWorkTree)
    ));
    repo.write("old.java", "old");
    repo.write("removed.kt", "removed");
    repo.write(".vlie.toml", "# original configuration");
    repo.write("build.gradle.kts", "// original build");
    repo.commit();
    repo.git(&["checkout", "-b", "feature"]);
    repo.git(&["rm", "removed.kt"]);
    repo.write("new.kt", "new");
    repo.write("script.kts", "val x = 1");
    repo.write("README.md", "documentation");
    repo.commit();
    repo.write("old.java", "dirty");
    repo.write("removed.kt", "untracked recreation");
    assert_eq!(
        repo.reader().changed_since("main").unwrap(),
        vec![PathBuf::from("new.kt"), PathBuf::from("script.kts")]
    );
    repo.write(".vlie.toml", "# changed configuration");
    repo.write("build.gradle.kts", "// changed build");
    assert!(matches!(
        repo.reader().changes(GitChangeScope::WorkingTree),
        Err(GitFallback::BuildInputChanged(_))
    ));
    assert_eq!(
        repo.reader().changed_since("main").unwrap(),
        vec![PathBuf::from("new.kt"), PathBuf::from("script.kts")]
    );
}

#[test]
fn staged_deletion_and_rename_followed_by_recreation() {
    let repo = Repo::new();
    repo.write("deleted.java", "old deleted");
    repo.write("renamed.kt", "old renamed");
    repo.commit();
    repo.git(&["rm", "deleted.java"]);
    repo.git(&["mv", "renamed.kt", "destination.kt"]);
    repo.write("deleted.java", "recreated deleted");
    repo.write("renamed.kt", "recreated renamed");
    let reader = repo.reader();
    let working = reader.changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(working.len(), 3);
    for (name, head) in [
        ("deleted.java", "old deleted"),
        ("renamed.kt", "old renamed"),
    ] {
        let change = working
            .iter()
            .find(|change| change.path == Path::new(name))
            .unwrap();
        assert_eq!(change.kind, GitChangeKind::Modified);
        assert_eq!(change.head.as_deref(), Some(head.as_bytes()));
    }
    let destination = working
        .iter()
        .find(|change| change.path == Path::new("destination.kt"))
        .unwrap();
    assert_eq!(destination.kind, GitChangeKind::Added);
    assert_eq!(destination.head, None);
    assert_eq!(
        reader.changes(GitChangeScope::Staged).unwrap(),
        vec![
            expected("deleted.java", GitChangeKind::Deleted, Some("old deleted")),
            expected(
                "destination.kt",
                GitChangeKind::Renamed(PathBuf::from("renamed.kt")),
                Some("old renamed")
            ),
        ]
    );
}

#[test]
fn raw_head_and_git_failure() {
    let repo = Repo::new();
    repo.write("Example.java", "original\n");
    repo.commit();
    repo.write(".gitattributes", "*.java filter=fixture\n");
    repo.git(&["config", "filter.fixture.smudge", "echo converted"]);
    repo.write("Example.java", "modified\n");
    let mut reader = repo.reader();
    let changes = reader.changes(GitChangeScope::WorkingTree).unwrap();
    assert_eq!(changes[0].head.as_deref(), Some(b"original\n".as_slice()));
    assert!(matches!(
        reader.changed_since("missing-ref"),
        Err(GitFallback::GitFailed(_))
    ));
    reader.executable = repo.root.path().join("missing-git");
    assert!(matches!(
        reader.changes(GitChangeScope::WorkingTree),
        Err(GitFallback::MissingGit)
    ));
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
fn configured_fsmonitor_is_disabled() {
    let repo = Repo::new();
    repo.write("A.java", "old");
    repo.commit();
    let hook = repo.root.path().join("monitor.sh");
    vlie_test_support::write_executable(&hook, "#!/bin/sh\ntouch monitor-ran\n").unwrap();
    repo.git(&["config", "core.fsmonitor", hook.to_str().unwrap()]);
    repo.write("A.java", "changed");
    assert_eq!(
        repo.reader()
            .changes(GitChangeScope::WorkingTree)
            .unwrap()
            .len(),
        1
    );
    assert!(!repo.root.path().join("monitor-ran").exists());
}

#[test]
fn staged_and_working_tree_status_combinations() {
    let repo = Repo::new();
    repo.write("mm.java", "original modified twice");
    repo.write("md.kt", "original modified then deleted");
    repo.write("rd-original.kt", "original renamed then deleted");
    repo.commit();
    repo.write("mm.java", "staged modified twice");
    repo.write("md.kt", "staged modified then deleted");
    repo.write("ad.java", "staged addition");
    repo.git(&["add", "mm.java", "md.kt", "ad.java"]);
    repo.git(&["mv", "rd-original.kt", "rd-destination.kt"]);
    repo.write("mm.java", "working tree modification");
    for path in ["md.kt", "ad.java", "rd-destination.kt"] {
        std::fs::remove_file(repo.root.path().join(path)).unwrap();
    }
    let reader = repo.reader();
    assert_eq!(
        reader.changes(GitChangeScope::Staged).unwrap(),
        vec![
            expected("ad.java", GitChangeKind::Added, None),
            expected(
                "md.kt",
                GitChangeKind::Modified,
                Some("original modified then deleted")
            ),
            expected(
                "mm.java",
                GitChangeKind::Modified,
                Some("original modified twice")
            ),
            expected(
                "rd-destination.kt",
                GitChangeKind::Renamed(PathBuf::from("rd-original.kt")),
                Some("original renamed then deleted")
            ),
        ]
    );
    assert_eq!(
        reader.changes(GitChangeScope::WorkingTree).unwrap(),
        vec![
            expected(
                "md.kt",
                GitChangeKind::Deleted,
                Some("original modified then deleted")
            ),
            expected(
                "mm.java",
                GitChangeKind::Modified,
                Some("original modified twice")
            ),
            expected(
                "rd-original.kt",
                GitChangeKind::Deleted,
                Some("original renamed then deleted")
            ),
        ]
    );
}

#[cfg(unix)]
#[test]
fn batch_failure_preserves_git_error_when_input_pipe_closes() {
    let repo = Repo::new();
    let executable = repo.root.path().join("failing-git");
    vlie_test_support::write_executable(
        &executable,
        "#!/bin/sh\nprintf 'fixture git error\\n' >&2\nexit 1\n",
    )
    .unwrap();
    let mut reader = repo.reader();
    reader.executable = executable;
    let oid = "0123456789012345678901234567890123456789";
    assert!(matches!(
        reader.head_blobs(std::iter::repeat_n(oid, 100_000)),
        Err(GitFallback::GitFailed(message)) if message == "fixture git error"
    ));
}

#[test]
fn merge_conflict_and_copy_detection_and_build_inputs_are_handled() {
    // 1. Referenced build input edit AND deletion both trigger BuildInputChanged.
    let repo = Repo::new();
    repo.write(
        "A.java",
        "public class A { int x = 1; int y = 2; int z = 3; }\n",
    );
    repo.write(
        "settings.gradle.kts",
        "dependencyResolutionManagement { versionCatalogs { create(\"libs\") { from(files(\"deps.toml\")) } } }\n",
    );
    repo.write("deps.toml", "[versions]\na = \"1\"\n");
    repo.commit();
    repo.write("deps.toml", "[versions]\na = \"2\"\n");
    let err = repo
        .reader()
        .changes(GitChangeScope::WorkingTree)
        .unwrap_err();
    assert!(
        matches!(err, GitFallback::BuildInputChanged(ref p) if p == Path::new("deps.toml")),
        "{err:?}"
    );
    assert!(
        !err.to_string()
            .contains("check the whole workspace instead"),
        "fallback reason should not repeat caller advice: {err}"
    );
    // Deleting the referenced catalog must still be recognized as a build input.
    std::fs::remove_file(repo.root.path().join("deps.toml")).unwrap();
    let del_err = repo
        .reader()
        .changes(GitChangeScope::WorkingTree)
        .unwrap_err();
    assert!(
        matches!(del_err, GitFallback::BuildInputChanged(ref p) if p == Path::new("deps.toml")),
        "{del_err:?}"
    );

    // 2. Merge conflict (`u ` in status) reports clear GitFailed.
    let conflict = Repo::new();
    conflict.write("Conflict.java", "class Conflict { int v = 0; }\n");
    conflict.commit();
    conflict.git(&["checkout", "-qb", "side"]);
    conflict.write("Conflict.java", "class Conflict { int v = 1; }\n");
    conflict.commit();
    conflict.git(&["checkout", "-q", "-"]);
    conflict.write("Conflict.java", "class Conflict { int v = 2; }\n");
    conflict.commit();
    let merge = conflict.git_output(&["merge", "--no-gpg-sign", "side"]);
    let merge_stdout = String::from_utf8_lossy(&merge.stdout);
    let merge_stderr = String::from_utf8_lossy(&merge.stderr);
    assert!(
        !merge.status.success() && merge_stdout.contains("CONFLICT"),
        "expected merge conflict; stdout={merge_stdout:?} stderr={merge_stderr:?}"
    );

    let wt_err = conflict
        .reader()
        .changes(GitChangeScope::WorkingTree)
        .unwrap_err();
    assert!(
        matches!(wt_err, GitFallback::GitFailed(ref msg) if msg.contains("conflict")),
        "{wt_err:?}"
    );
}

#[cfg(unix)]
#[test]
fn symlink_in_head_replaced_by_regular_file_has_no_head_blob() {
    let repo = Repo::new();
    repo.write("Real.java", "class Real {}\n");
    std::os::unix::fs::symlink("Real.java", repo.root.path().join("Link.java")).unwrap();
    repo.commit();

    std::fs::remove_file(repo.root.path().join("Link.java")).unwrap();
    repo.write("Link.java", "class Link {}\n");

    let changes = repo.reader().changes(GitChangeScope::WorkingTree).unwrap();
    let link = changes
        .iter()
        .find(|c| c.path == Path::new("Link.java"))
        .expect("Link.java change");
    assert_eq!(
        link.head, None,
        "symlink target text must not be treated as HEAD Java source"
    );
}
