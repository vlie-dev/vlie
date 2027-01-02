// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The worktree delta equals what `git status --porcelain` reports.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use tempfile::TempDir;
use vlie_workspace_git::{DeltaMethod, WorktreeDelta, worktree_delta};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("directories");
    fs::write(path, text).expect("write");
}

const FILES: &[(&str, &str)] = &[
    (".gitignore", "ignored/\n*.tmp.java\n"),
    ("build.gradle.kts", "plugins { java }\n"),
    ("gradle/libs.versions.toml", "[versions]\n"),
    ("src/Keep.java", "class Keep {}\n"),
    ("src/Edit.java", "class Edit {}\n"),
    ("src/SameSize.kt", "val a = 1\n"),
    ("src/Gone.java", "class Gone {}\n"),
    ("src/Old.kts", "println(1)\n"),
    ("src/deep/er/Staged.java", "class Staged {}\n"),
    ("src/Touched.java", "class Touched {}\n"),
    ("README.md", "text\n"),
];

/// A main worktree and a linked one at the same commit.
struct Fixture {
    _dir: TempDir,
    base: PathBuf,
    target: PathBuf,
}

fn fixture(split: bool, version: &str) -> Fixture {
    let dir = TempDir::new().expect("tempdir");
    let base = dir.path().join("base");
    fs::create_dir(&base).expect("base");
    git(&base, &["init", "-q"]);
    write(&base, ".git/info/exclude", "excluded/\n");
    for (path, text) in FILES {
        write(&base, path, text);
    }
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "base"]);
    let target = dir.path().join("target");
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            target.to_str().expect("path"),
        ],
    );
    for root in [&base, &target] {
        git(root, &["update-index", "--index-version", version]);
        if split {
            git(root, &["update-index", "--split-index"]);
        }
    }
    Fixture {
        _dir: dir,
        base,
        target,
    }
}

/// Modify, add, delete, rename and leave files untracked, staged or not.
fn change(root: &Path) {
    write(root, "src/Edit.java", "class Edit { int x; }\n");
    write(root, "src/SameSize.kt", "val a = 2\n");
    write(root, "src/deep/er/Staged.java", "class Staged { }\n");
    write(root, "src/Added.java", "class Added {}\n");
    git(root, &["add", "src/deep/er/Staged.java", "src/Added.java"]);
    fs::remove_file(root.join("src/Gone.java")).expect("delete");
    git(root, &["mv", "src/Old.kts", "src/New.kts"]);
    write(root, "src/fresh/Untracked.java", "class Untracked {}\n");
    write(root, "app/pom.xml", "<project/>\n");
    write(root, "gradle/libs.versions.toml", "[versions]\na = \"1\"\n");
    write(root, "src/Touched.java", "class Touched {}\n");
    write(root, "notes.txt", "not a source\n");
    write(root, "ignored/Skipped.java", "class Skipped {}\n");
    write(root, "src/Scratch.tmp.java", "class Scratch {}\n");
    write(root, "excluded/Local.java", "class Local {}\n");
}

#[derive(Debug, Default, PartialEq)]
struct Delta {
    added: Vec<PathBuf>,
    modified: Vec<PathBuf>,
    deleted: Vec<PathBuf>,
}

impl From<WorktreeDelta> for Delta {
    fn from(delta: WorktreeDelta) -> Delta {
        Delta {
            added: delta.added,
            modified: delta.modified,
            deleted: delta.deleted,
        }
    }
}

/// What `git status` says about the delta files of `root`.
fn status(root: &Path) -> Delta {
    let text = git(
        root,
        &[
            "status",
            "--porcelain",
            "--no-renames",
            "--untracked-files=all",
        ],
    );
    let mut delta = Delta::default();
    for line in text.lines() {
        let (code, path) = line.split_at(3);
        let is_delta = [".java", ".kt", ".kts", "pom.xml", ".versions.toml"]
            .iter()
            .any(|suffix| path.ends_with(suffix));
        if !is_delta {
            continue;
        }
        let list = match code.trim() {
            "??" | "A" => &mut delta.added,
            "D" => &mut delta.deleted,
            _ => &mut delta.modified,
        };
        list.push(PathBuf::from(path));
    }
    delta.added.sort();
    delta.modified.sort();
    delta.deleted.sort();
    delta
}

fn diff(base: &Path, target: &Path, method: DeltaMethod) -> Delta {
    let delta = worktree_delta(base, target, &[]).expect("delta");
    assert_eq!(delta.method, method);
    delta.into()
}

fn assert_matches_status(split: bool, version: &str) {
    let fixture = fixture(split, version);
    let clean = diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(clean, Delta::default());
    change(&fixture.target);
    let expected = status(&fixture.target);
    assert_eq!(expected.added.len(), 4, "{expected:?}");
    assert_eq!(expected.deleted.len(), 2, "{expected:?}");
    assert_eq!(expected.modified.len(), 4, "{expected:?}");
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(found, expected);
}

#[test]
fn index_v2_delta_equals_git_status() {
    assert_matches_status(false, "2");
}

#[test]
fn index_v3_delta_equals_git_status() {
    assert_matches_status(false, "3");
}

#[test]
fn index_v4_delta_equals_git_status() {
    assert_matches_status(false, "4");
}

#[test]
fn split_index_delta_equals_git_status() {
    assert_matches_status(true, "2");
    assert_matches_status(true, "4");
}

#[test]
fn split_index_reads_its_shared_part() {
    let fixture = fixture(true, "4");
    let git_dir = fixture.base.join(".git");
    let shared = fs::read_dir(&git_dir)
        .expect("git dir")
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("sharedindex.")
        })
        .expect("git wrote a shared index");
    fs::remove_file(shared.path()).expect("remove");
    diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
}

#[test]
fn corrupt_index_walks_to_the_same_delta() {
    let fixture = fixture(false, "2");
    change(&fixture.target);
    let expected = status(&fixture.target);
    let index = fixture.base.join(".git/index");
    let mut bytes = fs::read(&index).expect("index");
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(&index, bytes).expect("corrupt");
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
    assert_eq!(found, expected);
}

#[test]
fn unsupported_index_version_walks() {
    let fixture = fixture(false, "2");
    let index = fixture.base.join(".git/index");
    let mut bytes = fs::read(&index).expect("index");
    bytes[7] = 9;
    let body = bytes.len() - 20;
    bytes[body..].fill(0);
    fs::write(&index, bytes).expect("version");
    diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
}

#[test]
fn trees_outside_git_walk_to_the_same_delta() {
    let fixture = fixture(false, "2");
    change(&fixture.target);
    let expected = status(&fixture.target);
    // Only the repository says to ignore it, and the repository is about to go.
    fs::remove_dir_all(fixture.target.join("excluded")).expect("remove");
    for root in [&fixture.base, &fixture.target] {
        let dot_git = root.join(".git");
        if dot_git.is_dir() {
            continue;
        }
        fs::remove_file(dot_git).expect("unlink");
    }
    fs::rename(fixture.base.join(".git"), fixture._dir.path().join("moved")).expect("move");
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
    assert_eq!(found, expected);
}

#[test]
fn listed_ignored_files_are_compared() {
    let fixture = fixture(false, "2");
    write(
        &fixture.base,
        "ignored/Generated.java",
        "class Generated {}\n",
    );
    write(
        &fixture.target,
        "ignored/Generated.java",
        "class Generated { int y; }\n",
    );
    let unlisted = diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(unlisted, Delta::default());
    let listed = [fixture.base.join("ignored/Generated.java")];
    let delta = worktree_delta(&fixture.base, &fixture.target, &listed).expect("delta");
    assert_eq!(delta.modified, [PathBuf::from("ignored/Generated.java")]);
}

#[test]
fn a_root_below_the_worktree_top_reads_its_part_of_the_index() {
    let fixture = fixture(false, "2");
    change(&fixture.target);
    let found = diff(
        &fixture.base.join("src"),
        &fixture.target.join("src"),
        DeltaMethod::GitIndex,
    );
    assert!(
        found.modified.contains(&PathBuf::from("Edit.java")),
        "{found:?}"
    );
    assert!(
        found.deleted.contains(&PathBuf::from("Gone.java")),
        "{found:?}"
    );
    assert!(
        found.added.contains(&PathBuf::from("fresh/Untracked.java")),
        "{found:?}"
    );
}

#[test]
fn a_nested_worktree_is_not_walked() {
    let fixture = fixture(false, "2");
    let nested = fixture.target.join("nested");
    git(
        &fixture.base,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            nested.to_str().expect("path"),
        ],
    );
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(found, Delta::default());
}

#[test]
fn the_index_is_neither_locked_nor_rewritten() {
    let fixture = fixture(false, "2");
    let index = fixture.base.join(".git/index");
    let before = fs::read(&index).expect("index");
    write(&fixture.base, ".git/index.lock", "");
    diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(fs::read(&index).expect("index"), before);
}

#[test]
fn a_missing_root_is_an_error() {
    let dir = TempDir::new().expect("tempdir");
    let missing = dir.path().join("missing");
    assert!(worktree_delta(dir.path(), &missing, &[]).is_err());
}

/// Overwrite the header of the index of the worktree at `root`.
fn damage_index(root: &Path) {
    let index = git(root, &["rev-parse", "--git-path", "index"]);
    fs::write(root.join(index.trim()), "damaged").expect("damage");
}

#[test]
fn a_submodule_is_walked_with_and_without_the_indexes() {
    let fixture = fixture(false, "2");
    let library = fixture._dir.path().join("library");
    fs::create_dir(&library).expect("library");
    git(&library, &["init", "-q"]);
    write(&library, "Lib.java", "class Lib {}\n");
    git(&library, &["add", "-A"]);
    git(&library, &["commit", "-qm", "library"]);
    let allow = "protocol.file.allow=always";
    let url = library.to_str().expect("path");
    git(
        &fixture.base,
        &["-c", allow, "submodule", "add", "-q", url, "lib"],
    );
    git(&fixture.base, &["commit", "-qm", "submodule"]);
    let commit = git(&fixture.base, &["rev-parse", "HEAD"]);
    git(&fixture.target, &["checkout", "-q", commit.trim()]);
    git(
        &fixture.target,
        &["-c", allow, "submodule", "update", "-q", "--init"],
    );
    write(&fixture.target, "lib/Lib.java", "class Lib { int x; }\n");

    let expected = Delta {
        modified: vec![PathBuf::from("lib/Lib.java")],
        ..Delta::default()
    };
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::GitIndex);
    assert_eq!(found, expected);
    damage_index(&fixture.base);
    damage_index(&fixture.target);
    let walked = diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
    assert_eq!(walked, expected);
}

#[test]
fn one_readable_index_still_names_tracked_ignored_files() {
    let fixture = fixture(false, "2");
    let path = "ignored/Forced.java";
    write(&fixture.base, path, "class Forced {}\n");
    write(&fixture.target, path, "class Forced { int x; }\n");
    git(&fixture.target, &["add", "-f", path]);
    damage_index(&fixture.base);
    let found = diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
    assert_eq!(found.modified, [PathBuf::from(path)]);
}

/// Set the mtime of the file at `path` to `seconds` after the epoch.
fn date(path: &Path, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let file = fs::File::options().write(true).open(path).expect("open");
    file.set_modified(time).expect("date");
}

/// Make every entry of the index of the worktree at `root` racy or not, by
/// moving the time the index was written to before or after all its files.
fn date_index(root: &Path, racy: bool) {
    let index = git(root, &["rev-parse", "--git-path", "index"]);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after the epoch");
    let seconds = if racy { 1 } else { now.as_secs() + 60 };
    date(&root.join(index.trim()), seconds);
}

/// A fixture in which no entry of either index is stale or racy. The files
/// are dated long before the index records them, so `git` finds none racy.
fn settled() -> Fixture {
    let fixture = fixture(false, "2");
    for root in [&fixture.base, &fixture.target] {
        for (path, _) in FILES {
            date(&root.join(path), 1000);
        }
        git(root, &["update-index", "--really-refresh"]);
        date_index(root, false);
    }
    fixture
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn delta_of(fixture: &Fixture) -> WorktreeDelta {
    worktree_delta(&fixture.base, &fixture.target, &[]).expect("delta")
}

/// The delta files both fixtures track.
const TRACKED_DELTA_FILES: usize = 9;

#[test]
fn fresh_entries_are_compared_without_a_read() {
    let fixture = settled();
    write(&fixture.target, "src/Edit.java", "class Edit { int y; }\n");
    write(&fixture.target, "src/SameSize.kt", "val a = 9\n");
    date(&fixture.target.join("src/Edit.java"), 2000);
    date(&fixture.target.join("src/SameSize.kt"), 2000);
    git(&fixture.target, &["commit", "-qam", "change"]);
    date_index(&fixture.target, false);
    let delta = delta_of(&fixture);
    assert_eq!(delta.modified, paths(&["src/Edit.java", "src/SameSize.kt"]));
    assert_eq!((delta.added, delta.deleted), (vec![], vec![]));
    assert_eq!(delta.files_read, 0);
}

#[test]
fn only_the_stale_side_is_read() {
    let fixture = settled();
    // The same content, written again, and another content of the same size.
    write(&fixture.target, "src/Edit.java", "class Edit {}\n");
    write(&fixture.target, "src/SameSize.kt", "val a = 2\n");
    let delta = delta_of(&fixture);
    assert_eq!(delta.modified, paths(&["src/SameSize.kt"]));
    assert_eq!(delta.files_read, 2);
}

#[test]
fn a_racy_entry_is_read() {
    let fixture = settled();
    date_index(&fixture.base, true);
    let delta = delta_of(&fixture);
    assert_eq!(delta.modified, paths(&[]));
    assert_eq!(delta.files_read, TRACKED_DELTA_FILES);
}

#[test]
fn changes_in_the_base_alone_are_reported_backwards() {
    let fixture = settled();
    write(&fixture.base, "src/Edit.java", "class Edit { int z; }\n");
    write(&fixture.base, "src/OnlyBase.java", "class OnlyBase {}\n");
    fs::remove_file(fixture.base.join("src/Gone.java")).expect("delete");
    write(&fixture.base, "src/fresh/Untracked.kt", "val u = 1\n");
    let delta = delta_of(&fixture);
    assert_eq!(delta.added, paths(&["src/Gone.java"]));
    assert_eq!(delta.modified, paths(&["src/Edit.java"]));
    assert_eq!(
        delta.deleted,
        paths(&["src/OnlyBase.java", "src/fresh/Untracked.kt"])
    );
}

#[test]
fn a_damaged_fallback_reports_every_change() {
    for damage in ["version", "shared index"] {
        let fixture = fixture(damage == "shared index", "2");
        change(&fixture.target);
        let expected = status(&fixture.target);
        let git_dir = fixture.base.join(".git");
        if damage == "version" {
            let index = git_dir.join("index");
            let mut bytes = fs::read(&index).expect("index");
            bytes[7] = 9;
            fs::write(&index, bytes).expect("version");
        } else {
            for entry in fs::read_dir(&git_dir).expect("git dir") {
                let entry = entry.expect("entry");
                let name = entry.file_name();
                if name.to_string_lossy().starts_with("sharedindex.") {
                    fs::remove_file(entry.path()).expect("remove");
                }
            }
        }
        let found = diff(&fixture.base, &fixture.target, DeltaMethod::Walk);
        assert_eq!(found, expected, "{damage}");
    }
}

#[test]
fn the_walk_settles_a_tie_by_content() {
    let fixture = fixture(false, "2");
    damage_index(&fixture.base);
    write(&fixture.target, "src/SameSize.kt", "val a = 2\n");
    for (path, _) in FILES {
        date(&fixture.base.join(path), 1000);
        date(&fixture.target.join(path), 1000);
    }
    // Equal size and mtime are taken as unchanged.
    let delta = delta_of(&fixture);
    assert_eq!((delta.modified, delta.files_read), (vec![], 0));
    date(&fixture.target.join("src/SameSize.kt"), 2000);
    date(&fixture.target.join("src/Keep.java"), 2000);
    let delta = delta_of(&fixture);
    assert_eq!(delta.method, DeltaMethod::Walk);
    assert_eq!(delta.modified, paths(&["src/SameSize.kt"]));
    assert_eq!(delta.files_read, 4);
}

/// Check `path` out again in the worktree at `root`, under its current rules.
fn check_out_again(root: &Path, path: &str) {
    fs::remove_file(root.join(path)).expect("remove");
    git(root, &["checkout", "-q", "--", path]);
    date(&root.join(path), 3000);
    git(root, &["update-index", "--refresh"]);
    date_index(root, false);
}

#[test]
fn worktrees_that_convert_differently_are_compared_by_content() {
    let fixture = settled();
    // A filter that keeps the size, so only the content tells.
    git(&fixture.base, &["config", "filter.swap.smudge", "tr e E"]);
    git(&fixture.base, &["config", "filter.swap.clean", "tr E e"]);
    write(&fixture.target, ".gitattributes", "*.java filter=swap\n");
    check_out_again(&fixture.target, "src/Keep.java");
    assert_eq!(
        fs::read_to_string(fixture.target.join("src/Keep.java")).expect("read"),
        "class KEEp {}\n"
    );
    let delta = delta_of(&fixture);
    assert_eq!(delta.method, DeltaMethod::GitIndex);
    assert_eq!(delta.modified, paths(&["src/Keep.java"]));
}

#[test]
fn a_checkout_with_other_line_endings_is_modified() {
    let fixture = settled();
    git(&fixture.base, &["config", "core.autocrlf", "true"]);
    check_out_again(&fixture.target, "src/Keep.java");
    let delta = delta_of(&fixture);
    assert_eq!(delta.modified, paths(&["src/Keep.java"]));
    assert_eq!(delta.files_read, 0);
    // Rewritten without a change next to a converted checkout.
    write(&fixture.base, "src/Keep.java", "class Keep {}\r\n");
    assert_eq!(delta_of(&fixture).modified, paths(&[]));
}

#[test]
fn the_repository_excludes_file_hides_untracked_files() {
    let fixture = fixture(false, "2");
    let excludes = fixture._dir.path().join("excludes");
    fs::write(&excludes, "Private*.java\n").expect("excludes");
    let excludes = excludes.to_str().expect("path");
    git(&fixture.base, &["config", "core.excludesFile", excludes]);
    write(
        &fixture.target,
        "src/PrivateOne.java",
        "class PrivateOne {}\n",
    );
    write(&fixture.target, "src/Public.java", "class Public {}\n");
    assert_eq!(delta_of(&fixture).added, paths(&["src/Public.java"]));
}

/// The users' global rules come from the environment, so the delta runs in a
/// child process of this test.
#[test]
fn the_global_excludes_file_hides_untracked_files() {
    const ROOTS: &str = "VLIE_DELTA_TEST_ROOTS";
    if let Some(roots) = std::env::var_os(ROOTS) {
        let roots = PathBuf::from(roots);
        let delta = worktree_delta(&roots.join("base"), &roots.join("target"), &[]);
        assert_eq!(delta.expect("delta").added, paths(&["src/Public.java"]));
        return;
    }
    let fixture = fixture(false, "2");
    let dir = fixture._dir.path();
    fs::write(dir.join("excludes"), "Private*.java\n").expect("excludes");
    let config = format!("[core]\n\texcludesFile = {}/excludes\n", dir.display());
    fs::write(dir.join("gitconfig"), config).expect("config");
    write(
        &fixture.target,
        "src/PrivateOne.java",
        "class PrivateOne {}\n",
    );
    write(&fixture.target, "src/Public.java", "class Public {}\n");
    let status = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "delta::the_global_excludes_file_hides_untracked_files",
        ])
        .env("GIT_CONFIG_GLOBAL", dir.join("gitconfig"))
        .env(ROOTS, dir)
        .status()
        .expect("child test");
    assert!(status.success());
}

#[test]
fn every_kind_of_build_input_is_compared() {
    let fixture = fixture(false, "2");
    let inputs = [
        "buildSrc/src/main/resources/plugin.txt",
        "gradle.properties",
        "gradle/custom-deps.toml",
        "gradle/wrapper/gradle-wrapper.properties",
        "scripts/shared.conf",
        ".mvn/maven.config",
        ".mvn/extensions.xml",
        "parent/company.xml",
        "tools/convention.gradle",
    ];
    for root in [&fixture.base, &fixture.target] {
        write(
            root,
            "settings.gradle",
            "dependencyResolutionManagement { versionCatalogs { create('c') {\n\
             from(files('gradle/custom-deps.toml')) } } }\n",
        );
        write(
            root,
            "app/build.gradle",
            "apply from: '../scripts/shared.conf'\n",
        );
        write(
            root,
            "app/pom.xml",
            "<project><parent><relativePath>../parent/company.xml</relativePath>\
             </parent></project>\n",
        );
        for input in inputs {
            write(root, input, "a=1\n");
        }
    }
    assert_eq!(delta_of(&fixture).modified, paths(&[]));
    for input in inputs {
        write(&fixture.target, input, "a=22\n");
    }
    write(&fixture.target, "buildSrc/build/output.txt", "output\n");
    write(&fixture.target, "docs/other.toml", "a=1\n");
    let mut expected = paths(&inputs);
    expected.sort();
    let delta = delta_of(&fixture);
    assert_eq!(delta.modified, expected);
    assert_eq!(delta.added, paths(&[]));
}

#[cfg(unix)]
#[test]
fn circular_symlink_is_treated_as_absent_and_git_config_comments_work() {
    let fixture = settled();
    // Self-referential symlink (ELOOP) must not abort delta computation.
    std::os::unix::fs::symlink("Loop.java", fixture.target.join("src/Loop.java")).unwrap();
    // Trailing `#` comment on a git config line must still parse `core.attributesFile`,
    // marking the repo as content-rewriting so a stale file whose working-tree bytes
    // match the raw blob is still compared against the other worktree's filtered bytes.
    let attrs = fixture._dir.path().join("global-attrs");
    fs::write(&attrs, "*.java filter=swap\n").unwrap();
    git(&fixture.base, &["config", "filter.swap.smudge", "tr e E"]);
    git(&fixture.base, &["config", "filter.swap.clean", "tr E e"]);
    let config_path = fixture.base.join(".git/config");
    let mut cfg = fs::read_to_string(&config_path).unwrap();
    cfg.push_str(&format!(
        "\n[core] # inline header comment\n\tattributesFile = {} # trailing comment\n",
        attrs.display()
    ));
    fs::write(&config_path, cfg).unwrap();

    // Base holds filtered bytes (`class KEEp {}`), while target has a stale
    // working-tree file holding unfiltered bytes (`class Keep {}`, which hash
    // to the index blob). Only `rewrites_content() == true` catches the diff.
    check_out_again(&fixture.base, "src/Keep.java");
    assert_eq!(
        fs::read_to_string(fixture.base.join("src/Keep.java")).unwrap(),
        "class KEEp {}\n"
    );
    write(&fixture.target, "src/Keep.java", "class Keep {}\n");
    date(&fixture.target.join("src/Keep.java"), 4000);

    let delta = delta_of(&fixture);
    assert_eq!(delta.method, DeltaMethod::GitIndex);
    assert!(
        delta.modified.contains(&PathBuf::from("src/Keep.java")),
        "{delta:?}"
    );
}

#[test]
fn decodable_index_with_unsafe_path_entries_falls_back_to_walk() {
    use gix_index::hash::{Kind, hasher};

    let fixture = fixture(false, "2");
    let index = fixture.base.join(".git/index");
    let changed = "src/Edit.java";
    write(
        &fixture.target,
        changed,
        "class Edited { int different; }\n",
    );
    for name in [
        b"src/../Escaped.java".as_slice(),
        b"src/./Dot.java",
        b"src//Empty.java",
        b"src/Null\0Name.java",
    ] {
        // A v2 index with one ordinary file entry. Explicit path length
        // admits even an embedded NUL to the decoder's path storage.
        let mut bytes = b"DIRC".to_vec();
        bytes.extend_from_slice(&2_u32.to_be_bytes());
        bytes.extend_from_slice(&1_u32.to_be_bytes());
        let start = bytes.len();
        for word in [0_u32, 0, 0, 0, 0, 0, 0o100644, 0, 0, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&[0x11; 20]);
        bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
        bytes.extend_from_slice(name);
        let padding = 8 - (bytes.len() - start) % 8;
        bytes.resize(bytes.len() + padding, 0);
        let mut hash = hasher(Kind::Sha1);
        hash.update(&bytes);
        let hash = hash.try_finalize().unwrap();
        bytes.extend_from_slice(hash.as_slice());
        fs::write(&index, bytes).unwrap();
        // Confirm this case reaches Vlie's admission check after decoding.
        let decoded = gix_index::File::at(&index, Kind::Sha1, false, Default::default()).unwrap();
        assert_eq!(decoded.entries().len(), 1);
        assert_eq!(decoded.entries()[0].path(&decoded), name);
        let delta = worktree_delta(&fixture.base, &fixture.target, &[]).unwrap();
        assert_eq!(delta.method, DeltaMethod::Walk, "{name:?}");
        assert_eq!(delta.modified, [PathBuf::from(changed)]);
        assert!(delta.added.is_empty());
        assert!(delta.deleted.is_empty());
    }
}
