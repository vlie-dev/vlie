// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release command integration tests using temporary Git repositories.

mod bundle_public;
mod public_call;
mod sbom_public;
mod tools_public;
mod vsix_public;

use self::public_call::{PublicOutput, public_call, public_child};
use super::xtask;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::Path,
    process::{Command, ExitCode, Output},
};
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgSign=false",
            "-c",
            "core.hooksPath=.no-hooks",
        ])
        .args(args)
        .current_dir(root)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
fn write(root: &Path, name: &str, text: &str) -> Result<()> {
    let path = root.join(name);
    fs::create_dir_all(path.parent().context("fixture parent")?)?;
    fs::write(path, text)?;
    Ok(())
}
fn repo(tags: &[&str], files: &[(&str, &str)]) -> Result<TempDir> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    write(root, "Cargo.toml", "[workspace]\nmembers = []\n")?;
    write(
        root,
        "CHANGELOG.md",
        "## [Unreleased]\n\n### Fixed\n\n- Manual entry.\n",
    )?;
    for (name, text) in files {
        write(root, name, text)?;
    }
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "feat(cli): old entry"])?;
    for tag in tags {
        git(root, &["tag", tag])?;
    }
    git(
        root,
        &["commit", "--allow-empty", "-qm", "fix(cli): new entry"],
    )?;
    Ok(dir)
}
fn prepare(root: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new(xtask())
        .args(["release-notes", "prepare"])
        .args(args)
        .current_dir(root)
        .output()?)
}
#[test]
fn prepares_releases_from_highest_numeric_tag() {
    let cases: &[(&[&str], &[&str], &str)] = &[
        (&[], &[], "0.0.1-pre-alpha"),
        (
            &["v0.0.1"],
            &["--channel", "pre-release"],
            "0.0.2-pre-alpha",
        ),
        (&["v0.0.1", "v0.0.2-pre-alpha"], &[], "0.0.3-pre-alpha"),
        (
            &["v0.0.2-pre-alpha"],
            &["--version", "0.1.0-alpha", "--channel", "pre-release"],
            "0.1.0-alpha",
        ),
        (&["v0.1.0-alpha", "v0.0.9"], &[], "0.1.1-alpha"),
        (
            &["v0.1.9"],
            &["--next", "minor", "--channel", "release"],
            "0.2.0",
        ),
        (
            &["v0.2.4"],
            &["--next", "major", "--channel", "release"],
            "1.0.0",
        ),
        (
            &["v0.9.9", "v0.10.3", "v2.0.0-rc.1", "v3.00.0"],
            &[],
            "0.10.4",
        ),
        (
            &["v0.2.4"],
            &["--next", "major", "--version", "0.3.2"],
            "0.3.2",
        ),
        (
            &["v0.23.0-rc"],
            &["--next", "major", "--version", "1.0.0"],
            "1.0.0",
        ),
    ];
    for (tags, options, expected) in cases {
        let root = repo(tags, &[]).unwrap();
        let result = prepare(root.path(), options).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let out = String::from_utf8(result.stdout).unwrap();
        let heading = regex::Regex::new(&format!(
            r"^## \[{}\] - \d{{4}}-\d{{2}}-\d{{2}}",
            regex::escape(expected)
        ))
        .unwrap();
        assert!(heading.is_match(&out));
        assert!(out.contains("- Manual entry."));
        if !tags.is_empty() {
            assert!(out.contains("- New entry"));
            assert!(!out.contains("- Old entry"));
        }
    }
}

#[test]
fn refuses_invalid_versions_and_channel_mismatches() {
    let cases: &[(&[&str], &[&str], &str)] = &[
        (&["v0.23.0-rc"], &["--next", "major"], "--version"),
        (&["v0.0.5-pre-alpha"], &["--next", "minor"], "--version"),
        (
            &["v0.0.1"],
            &["--channel", "release"],
            "requires the pre-release channel",
        ),
        (
            &["v0.2.4"],
            &["--version", "0.2.4-alpha"],
            "reuses numeric version",
        ),
        (
            &["v0.1.0-alpha"],
            &["--version", "0.1.1-beta"],
            "must retain the stage",
        ),
        (&["v0.2.4"], &["--version", "0.2.3"], "greater than"),
        (
            &["v0.2.4"],
            &["--version", "0.03.0"],
            "Invalid release version",
        ),
        (
            &["v0.2.4-alpha"],
            &["--next", "minor", "--channel", "release"],
            "pre-release",
        ),
        (
            &["v0.2.4"],
            &["--next", "major", "--channel", "pre-release"],
            "release channel",
        ),
        (
            &["v0.2.4"],
            &["--version", "0.4.0", "--channel", "pre-release"],
            "release channel",
        ),
    ];
    for (tags, options, message) in cases {
        let root = repo(tags, &[]).unwrap();
        let result = prepare(root.path(), options).unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{result:?}"
        );
    }
}

/// `gh` for the checks of a preparation: the runs of CI, the jobs of one run,
/// and the milestones.
#[cfg(unix)]
const PREPARATION_GH: &str = r#"#!/bin/sh
case "$*" in
  *actions/workflows/ci.yml/runs*) printf '%s' "$CI_RUNS" ;;
  *actions/runs/7/jobs*) printf '%s' "$CI_JOBS" ;;
  *milestones*) printf '%s' "$MILESTONES" ;;
  *) echo "unexpected call: $*" >&2; exit 1 ;;
esac
"#;

/// Each check of `release check-prepare` stops a preparation by itself.
#[cfg(unix)]
#[test]
fn a_preparation_needs_versions_notes_ci_and_a_closed_milestone() -> Result<()> {
    let dir = release_repo(true)?;
    let root = dir.path();
    let version = "0.0.2-pre-alpha";
    let applied = prepare(root, &["--apply", "--version", version])?;
    ensure!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "chore(release): fixture"])?;
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"])?;
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()?;
    let head = String::from_utf8(head.stdout)?.trim().to_owned();
    let tools = tempfile::tempdir()?;
    let gh = tools.path().join("gh");
    vlie_test_support::write_executable(&gh, PREPARATION_GH)?;
    let outputs = tools.path().join("outputs");

    let runs = format!(
        r#"{{"workflow_runs": [{{"id": 7, "event": "merge_group", "head_branch": "queue", "head_sha": "{head}", "conclusion": "success"}}]}}"#
    );
    let jobs = r#"[{"jobs": [{"name": "Code checks / Clippy", "conclusion": "success"}, {"name": "Tests / vlie-hir-queries", "conclusion": "success"}, {"name": "Parallel determinism / HikariCP", "conclusion": "success"}]}]"#;
    let closed = r#"[[{"title": "v0.0.2-pre-alpha", "state": "closed", "open_issues": 0}]]"#;
    let check = |env: &[(&str, &str)]| -> Result<(Output, String)> {
        fs::write(&outputs, "")?;
        let output = Command::new(xtask())
            .args(["release", "check-prepare"])
            .current_dir(root)
            .env("PATH", crate::support::prepend_path(tools.path())?)
            .env("GITHUB_REPOSITORY", "vlie-dev/vlie")
            .env("GITHUB_OUTPUT", &outputs)
            .env("CI_RUNS", &runs)
            .env("CI_JOBS", jobs)
            .env("MILESTONES", closed)
            .envs(env.iter().copied())
            .output()?;
        Ok((output, fs::read_to_string(&outputs)?))
    };
    let refused = |env: &[(&str, &str)], message: &str| -> Result<()> {
        let (output, written) = check(env)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{message}");
        assert!(stderr.contains(message), "{message}: {stderr}");
        assert_eq!(written, "", "{message}");
        Ok(())
    };

    let (output, written) = check(&[])?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(written.contains("version=0.0.2-pre-alpha\n"), "{written}");
    assert!(written.contains("build_id=prep+"), "{written}");

    refused(
        &[("CI_RUNS", r#"{"workflow_runs": []}"#)],
        "no CI run passed",
    )?;
    refused(
        &[(
            "CI_JOBS",
            r#"[{"jobs": [{"name": "Code checks", "conclusion": "skipped"}]}]"#,
        )],
        "no CI run passed",
    )?;
    refused(
        &[("MILESTONES", &closed.replace("closed", "open"))],
        "is not closed",
    )?;
    for (file, message) in [
        (
            "editors/sublime/package.json",
            "editors/sublime/package.json",
        ),
        ("skills/vlie-cli/SKILL.md", "skills/vlie-cli/SKILL.md"),
        ("CHANGELOG.md", version),
    ] {
        let text = fs::read_to_string(root.join(file))?;
        write(root, file, &text.replace(version, "0.0.1"))?;
        refused(&[], message)?;
        write(root, file, &text)?;
    }
    git(root, &["tag", "v0.0.2"])?;
    refused(&[], "reuses numeric version")?;
    git(root, &["tag", "-d", "v0.0.2"])?;
    git(
        root,
        &["commit", "--allow-empty", "-qm", "fix(cli): not on main"],
    )?;
    refused(&[], "a release needs a commit of main")
}

const MANIFESTS: [&str; 7] = [
    "editors/vscode/package.json",
    "editors/vscode/package-lock.json",
    "editors/vim/coc-vlie/package.json",
    "editors/vim/coc-vlie/package-lock.json",
    "editors/sublime/package.json",
    "grammars/package.json",
    "grammars/package-lock.json",
];

fn release_repo(valid_skill: bool) -> Result<TempDir> {
    let mut files = vec![
        (
            "Cargo.toml",
            "[package]\nname = \"vlie\"\nversion.workspace = true\n[workspace]\n[workspace.package]\nversion = \"0.0.1\"\n",
        ),
        ("src/lib.rs", ""),
        (
            "editors/zed/Cargo.toml",
            "[package]\nname = \"vlie-zed\"\nversion = \"0.0.1\"\n",
        ),
        (
            "editors/zed/Cargo.lock",
            "[[package]]\nname = \"vlie-zed\"\nversion = \"0.0.1\"\n",
        ),
        ("editors/zed/extension.toml", "version = \"0.0.1\"\n"),
        ("editors/neovim/lua/vlie/version.lua", "return '0.0.1'\n"),
        (
            "skills/vlie-cli/SKILL.md",
            "---\nname: vlie-cli\nvlie-skill-version: 0.0.1\n---\n\nBody mentioning vlie-skill-version: 0.0.1 stays untouched.\n",
        ),
        (
            "skills/vlie-mcp/SKILL.md",
            if valid_skill {
                "---\nname: vlie-mcp\nvlie-skill-version: \"0.0.1\"\n---\n\nBody.\n"
            } else {
                "---\nname: vlie-mcp\ndescription: [unterminated\nvlie-skill-version: 0.0.1\n---\nBody.\n"
            },
        ),
    ];
    for name in MANIFESTS {
        let text = if name.ends_with("-lock.json") {
            r#"{"version": "0.0.1", "packages": {"": {"version": "0.0.1"}}}"#
        } else if name == "editors/vscode/package.json" {
            r#"{"version": "0.0.1", "vlieVersion": "0.0.1", "description": "Vlie server. Vlie version 0.0.1."}"#
        } else {
            r#"{"version": "0.0.1"}"#
        };
        files.push((name, text));
    }
    repo(&["v0.0.1"], &files)
}

#[test]
fn apply_updates_full_and_registry_versions() {
    let dir = release_repo(true).unwrap();
    let root = dir.path();
    let full = "0.0.2-pre-alpha";

    // A failed Cargo update can create a lockfile before reporting failure.
    // It must leave the release repository eligible for a subsequent retry.
    let tools = tempfile::tempdir().unwrap();
    vlie_test_support::write_executable(
        tools.path().join("cargo"),
        "#!/bin/sh\nset -e\nprintf '%s\\n' partial > Cargo.lock\necho 'partial lockfile written' >&2\nexit 1\n",
    )
    .unwrap();
    let failed = Command::new(xtask())
        .args(["release-notes", "prepare", "--apply", "--version", full])
        .current_dir(root)
        .env("PATH", crate::support::prepend_path(tools.path()).unwrap())
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("partial lockfile written"));
    assert!(stderr.contains("cargo update failed"));
    assert!(!root.join("Cargo.lock").exists());
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(status.status.success());
    assert!(status.stdout.is_empty());

    let result = prepare(root, &["--apply", "--version", full]).unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for name in MANIFESTS {
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(name)).unwrap()).unwrap();
        let version = if name.starts_with("editors/vscode/") {
            "0.0.2"
        } else {
            full
        };
        assert_eq!(manifest["version"], version);
        if name.ends_with("-lock.json") {
            assert_eq!(manifest["packages"][""]["version"], version);
        }
        if name == "editors/vscode/package.json" {
            assert_eq!(manifest["vlieVersion"], full);
            assert_eq!(
                manifest["description"],
                format!("Vlie server. Vlie version {full}.")
            );
        }
    }
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "editors/zed/Cargo.toml",
        "editors/zed/Cargo.lock",
        "editors/zed/extension.toml",
    ] {
        assert!(
            fs::read_to_string(root.join(name))
                .unwrap()
                .contains(&format!("version = \"{full}\"")),
            "{name}"
        );
    }
    assert!(
        fs::read_to_string(root.join("editors/neovim/lua/vlie/version.lua"))
            .unwrap()
            .contains(&format!("return '{full}'"))
    );
    for skill in ["vlie-cli", "vlie-mcp"] {
        let text = fs::read_to_string(root.join(format!("skills/{skill}/SKILL.md"))).unwrap();
        assert!(text.contains(&format!("vlie-skill-version: {full}\n---")));
        if skill == "vlie-cli" {
            assert!(text.contains("Body mentioning vlie-skill-version: 0.0.1 stays untouched."));
        }
    }
    assert!(
        fs::read_to_string(root.join("CHANGELOG.md"))
            .unwrap()
            .contains(&format!("## [{full}]"))
    );
}

#[test]
fn apply_leaves_manifests_and_skills_untouched_on_invalid_frontmatter() {
    let dir = release_repo(false).unwrap();
    let result = prepare(dir.path(), &["--apply", "--version", "0.0.2-pre-alpha"]).unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("malformed YAML"));
    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(status.stdout.is_empty());
}

#[test]
fn apply_fails_before_writing_when_a_manifest_keeps_its_old_version() {
    for (name, text) in [
        ("Cargo.toml", "[workspace]\nmembers = []\n"),
        ("editors/zed/extension.toml", "version = '0.0.1'\n"),
        ("editors/neovim/lua/vlie/version.lua", "return \"0.0.1\"\n"),
        ("grammars/package.json", r#"{"version":"0.0.1"}"#),
        (
            "editors/vscode/package.json",
            r#"{"version": "0.0.1", "description": "Vlie server."}"#,
        ),
    ] {
        let dir = release_repo(true).unwrap();
        write(dir.path(), name, text).unwrap();
        git(dir.path(), &["commit", "-qam", "chore(fixture): change"]).unwrap();
        let result = prepare(dir.path(), &["--apply", "--version", "0.0.2-pre-alpha"]).unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(1), "{name}: {stderr}");
        assert!(stderr.contains(name), "{name}: {stderr}");
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(status.stdout.is_empty(), "{name}");
    }
}

#[test]
fn prepare_refuses_a_version_the_changelog_already_has() {
    for heading in ["## [0.0.2-pre-alpha]", "## 0.0.2-pre-alpha - 2026-12-01"] {
        let changelog =
            format!("## [Unreleased]\n\n### Fixed\n\n- Manual entry.\n\n{heading}\n\nOld.\n");
        let root = repo(&["v0.0.1"], &[("CHANGELOG.md", &changelog)]).unwrap();
        let result = prepare(root.path(), &[]).unwrap();
        assert_eq!(result.status.code(), Some(1), "{heading}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("already has a section"),
            "{heading}: {result:?}"
        );
    }
}

#[test]
fn acceptance_refuses_to_run_against_another_daemon() {
    let assets = tempfile::tempdir().unwrap();
    for (name, value) in [
        ("VLIE_DAEMON_ADDRESS", "unix:///nonexistent/vlied.sock"),
        ("VLIE_DAEMON_ENABLED", "false"),
    ] {
        let result = Command::new(xtask())
            .arg("release-acceptance")
            .arg(assets.path())
            .arg("1.2.3")
            .env(name, value)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(name), "{stderr}");
    }
}

#[test]
fn release_metadata_fields() {
    for (text, numeric, prerelease) in [
        ("0.0.2-pre-alpha", "0.0.2", "true"),
        ("0.22.0-beta", "0.22.0", "true"),
        ("1.0.0", "1.0.0", "false"),
    ] {
        for (field, expected) in [("numeric", numeric), ("prerelease", prerelease)] {
            let result = Command::new(xtask())
                .args(["release-version", text, field])
                .output()
                .unwrap();
            assert!(result.status.success());
            assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
        }
    }
}

fn prepare_current(root: &Path, args: &[&str]) -> Result<PublicOutput> {
    let arguments: Vec<_> = ["release-notes", "prepare"]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    public_call(Some(root), &arguments)
}

/// Run release preparation over actual commits after a tagged fixture release.
fn notes_for_commits(existing: &str, commits: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]).unwrap();
    write(root, "Cargo.toml", "[workspace]\nmembers = []\n").unwrap();
    write(
        root,
        "CHANGELOG.md",
        &format!("## [Unreleased]\n\n{existing}\n"),
    )
    .unwrap();
    git(root, &["add", "."]).unwrap();
    git(root, &["commit", "-qm", "chore(fixture): initial"]).unwrap();
    git(root, &["tag", "v0.0.1"]).unwrap();
    for &(subject, body) in commits.iter().rev() {
        git(
            root,
            &["commit", "--allow-empty", "-qm", subject, "-m", body],
        )
        .unwrap();
    }
    let result = prepare_current(root, &[]).unwrap();
    assert_eq!(result.status, ExitCode::SUCCESS, "{result:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .split_once("\n\n")
        .unwrap()
        .1
        .trim_end()
        .to_owned()
}

#[test]
fn breaking_commit_goes_under_breaking_heading() {
    if public_child() {
        return;
    }
    let drafted = notes_for_commits(
        "",
        &[
            ("feat(cli)!: drop the old flag", "Refs: #5"),
            ("fix(cli): keep going", ""),
        ],
    );
    assert!(drafted.starts_with("### Breaking\n\n- Drop the old flag (#5)"));
    assert!(drafted.contains("### Fixed\n\n- Keep going"));
    assert!(!drafted.contains("**Breaking:**"));
}

#[test]
fn handwritten_breaking_section_is_kept_apart() {
    if public_child() {
        return;
    }
    let existing = "### Fixed\n\n- Old fix.\n\n### Breaking\n\n- Old break.";
    let drafted = notes_for_commits(existing, &[("fix(cli): new fix", "")]);
    assert!(drafted.contains("### Breaking\n\n- Old break."));
    assert!(drafted.contains("### Fixed\n\n- Old fix.\n- New fix"));
}

#[test]
fn only_an_entry_that_names_the_same_issue_replaces_a_commit() {
    if public_child() {
        return;
    }
    let commits = [("fix(cli): new fix", "Refs: #12")];
    let other = notes_for_commits("### Fixed\n\n- Old fix (#123).", &commits);
    assert!(other.contains("- New fix (#12)"), "{other}");
    let same = notes_for_commits("### Fixed\n\n- Old fix (#12).", &commits);
    assert!(!same.contains("New fix"), "{same}");
}

#[test]
fn rejects_invalid_and_noncanonical_frontmatter() {
    if public_child() {
        return;
    }
    for (text, error) in [
        ("# No frontmatter\n", "no YAML frontmatter"),
        ("---\nname: a\n---\n\nBody.\n", "no vlie-skill-version"),
        (
            "---\nname: a\ndescription: [unterminated\nvlie-skill-version: 0.0.1\n---\n",
            "malformed YAML",
        ),
        (
            "---\nname: a\ndescription: \"unterminated\nvlie-skill-version: 0.0.1\n---\n",
            "malformed YAML",
        ),
        (
            "---\nname: a\nvlie-skill-version: 0.0.1\nvlie-skill-version: 0.0.1\n---\n",
            "duplicate vlie-skill-version",
        ),
        (
            "---\nname: a\n\"vlie-skill-version\": 0.0.1\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\nname: a\n'vlie-skill-version': 0.0.1\n---\n",
            "unquoted vlie-skill-version",
        ),
        (
            "---\nname: a\nvlie-skill-version: >-\n  0.0.1\n---\n",
            "single-line vlie-skill-version",
        ),
        (
            "---\nname: a\nvlie-skill-version:\n  0.0.1\n---\n",
            "single-line vlie-skill-version",
        ),
    ] {
        let dir = release_repo(true).unwrap();
        let manifest = fs::read_to_string(dir.path().join("Cargo.toml")).unwrap();
        write(
            dir.path(),
            "Cargo.toml",
            &manifest.replace("0.0.1", "0.0.2-pre-alpha"),
        )
        .unwrap();
        write(dir.path(), "skills/a/SKILL.md", text).unwrap();
        let result = public_call(Some(dir.path()), &["release", "check-prepare"]).unwrap();
        assert_eq!(result.status, ExitCode::FAILURE, "{text}: {result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(error),
            "{text}: {result:?}"
        );
    }
}

#[test]
fn a_tagged_number_is_not_released_again() {
    if public_child() {
        return;
    }
    for (tags, free) in [
        (&["v0.0.2"][..], false),
        (&["v0.0.2-pre-alpha"][..], false),
        // Tags outside the release policy hold the number as well.
        (&["v0.0.2-rc.1"][..], false),
        (&["v0.0.2+build.7"][..], false),
        (&["v0.0.1", "unrelated"][..], true),
    ] {
        let root = repo(tags, &[]).unwrap();
        let result = prepare_current(root.path(), &["--version", "0.0.2-pre-alpha"]).unwrap();
        assert_eq!(
            result.status == ExitCode::SUCCESS,
            free,
            "{tags:?}: {result:?}"
        );
        if !free {
            assert!(String::from_utf8_lossy(&result.stderr).contains("reuses numeric version"));
        }
    }
}

#[test]
fn the_version_comes_from_the_workspace_manifest() {
    if public_child() {
        return;
    }
    let root = repo(
        &[],
        &[(
            "Cargo.toml",
            "[workspace]\n[workspace.package]\nversion = \"0.1.0-alpha\"\n",
        )],
    )
    .unwrap();
    let check = || {
        public_call(
            Some(root.path()),
            &[
                "release",
                "check-tag",
                "--event",
                "workflow_dispatch",
                "--ref-name",
                "main",
            ],
        )
        .unwrap()
    };
    let result = check();
    assert_eq!(result.status, ExitCode::SUCCESS, "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout)
            .lines()
            .any(|line| line == "version=0.1.0-alpha")
    );
    write(root.path(), "Cargo.toml", "[workspace]\n").unwrap();
    let result = check();
    assert_eq!(result.status, ExitCode::FAILURE, "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("has no workspace version"));
}

/// Exercise only the public catalog listing; no training or measurement.
fn training_projects(
    language: Option<&str>,
    half: bool,
    bolt: bool,
    project: Option<&str>,
) -> Result<PublicOutput> {
    let mut arguments = vec!["pgo-train", "list"];
    if let Some(language) = language {
        arguments.extend(["--language", language]);
    }
    if half {
        arguments.push("--half");
    }
    if bolt {
        arguments.push("--bolt");
    }
    if let Some(project) = project {
        arguments.extend(["--project", project]);
    }
    public_call(None, &arguments)
}

#[test]
fn selected_respects_filters_and_rejects_unknown_project() -> Result<()> {
    if public_child() {
        return Ok(());
    }
    let expected_counts = [
        (None, false, false, 30),
        (None, true, false, 15),
        (None, false, true, 9),
        (None, true, true, 4),
        (Some("java"), false, false, 10),
        (Some("java"), true, false, 5),
        (Some("java"), false, true, 3),
        (Some("java"), true, true, 1),
        (Some("kotlin"), false, false, 10),
        (Some("kotlin"), true, false, 5),
        (Some("kotlin"), false, true, 3),
        (Some("kotlin"), true, true, 1),
        (Some("mixed"), false, false, 10),
        (Some("mixed"), true, false, 5),
        (Some("mixed"), false, true, 3),
        (Some("mixed"), true, true, 2),
    ];
    for (language, half, bolt, count) in expected_counts {
        let output = training_projects(language, half, bolt, None)?;
        assert_eq!(output.status, ExitCode::SUCCESS, "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout)?.lines().count(),
            count,
            "language={language:?} half={half} bolt={bolt}"
        );
    }

    let output = training_projects(None, true, true, None)?;
    assert_eq!(output.status, ExitCode::SUCCESS, "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)?
            .lines()
            .collect::<Vec<_>>(),
        vec!["vavr", "kotlin-result", "jackson-module-kotlin", "moshi"]
    );

    for (language, half, bolt, project) in [
        (None, false, false, "not-a-project"),
        (None, false, true, "hikaricp"),
        (Some("kotlin"), false, false, "jsoup"),
        (None, true, false, "jsoup"),
    ] {
        let output = training_projects(language, half, bolt, Some(project))?;
        assert_eq!(output.status, ExitCode::FAILURE, "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains(&format!("{project} isn't a training project"))
        );
    }
    Ok(())
}

const RELEASE_VERSION_FILES: [&str; 5] = [
    "Cargo.toml",
    "editors/zed/extension.toml",
    "editors/zed/Cargo.toml",
    "editors/zed/Cargo.lock",
    "editors/neovim/lua/vlie/version.lua",
];

fn check_prepare_current(root: &Path) -> PublicOutput {
    public_call(Some(root), &["release", "check-prepare"]).unwrap()
}

/// The scratch checkout has no origin/main, so version and changelog checks
/// must succeed for preparation to reach this Git-only guard. No GitHub
/// request or release build can take place in the fixture.
fn assert_reached_main_check(root: &Path) {
    let result = check_prepare_current(root);
    assert_eq!(result.status, ExitCode::FAILURE, "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("a release needs a commit of main"),
        "{error}"
    );
}

/// What this checkout declares is complete, so that a change to one file is
/// the only problem of a copy.
#[test]
fn every_file_that_carries_the_version_is_required_to() {
    if public_child() {
        return;
    }
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
    let manifest: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("Cargo.toml")).unwrap()).unwrap();
    let v = manifest["workspace"]["package"]["version"]
        .as_str()
        .unwrap();
    let copy = tempfile::tempdir().unwrap();
    let copy_file = |path: &Path| {
        let target = copy.path().join(path.strip_prefix(&root).unwrap());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(path, target).unwrap();
    };
    for name in MANIFESTS.into_iter().chain(RELEASE_VERSION_FILES) {
        copy_file(&root.join(name));
    }
    for entry in fs::read_dir(root.join("skills")).unwrap() {
        let path = entry.unwrap().path().join("SKILL.md");
        if path.is_file() {
            copy_file(&path);
        }
    }
    copy_file(&root.join("Cargo.lock"));
    let changelog = format!("## [{v}] - 2026-12-31\n\nChanges.\n");
    fs::write(copy.path().join("CHANGELOG.md"), changelog).unwrap();
    git(copy.path(), &["init", "-q"]).unwrap();
    git(
        copy.path(),
        &["commit", "--allow-empty", "-qm", "chore(fixture): initial"],
    )
    .unwrap();
    assert_reached_main_check(copy.path());

    let numeric = v.split('-').next().unwrap();
    let stale = "don't carry the workspace version";
    for (name, text, other, message) in [
        (
            "editors/vscode/package.json",
            format!("\"vlieVersion\": \"{v}\","),
            String::new(),
            "declares no vlieVersion",
        ),
        (
            "editors/vscode/package.json",
            format!("\"vlieVersion\": \"{v}\""),
            "\"vlieVersion\": \"0.0.1\"".to_owned(),
            stale,
        ),
        (
            "editors/vscode/package-lock.json",
            "\"packages\": {\n    \"\": {".to_owned(),
            "\"packages\": {\n    \"other\": {".to_owned(),
            "declares no version of its root package",
        ),
        (
            "editors/vscode/package-lock.json",
            format!("\"version\": \"{numeric}\""),
            "\"version\": \"0.0.1\"".to_owned(),
            stale,
        ),
        (
            "Cargo.lock",
            format!("name = \"vlied\"\nversion = \"{v}\""),
            "name = \"vlied\"\nversion = \"0.0.1\"".to_owned(),
            stale,
        ),
    ] {
        let path = copy.path().join(name);
        let original = fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        assert!(original.contains(&text), "{name}: {text}");
        fs::write(&path, original.replacen(&text, &other, 1)).unwrap();
        let result = check_prepare_current(copy.path());
        assert_eq!(result.status, ExitCode::FAILURE, "{result:?}");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(name), "{name}: {error}");
        assert!(error.contains(message), "{message}: {error}");
        fs::write(&path, original).unwrap();
    }
}

#[test]
fn a_lock_file_without_a_workspace_crate_is_refused() {
    if public_child() {
        return;
    }
    let dir = release_repo(true).unwrap();
    let root = dir.path();
    for name in MANIFESTS
        .into_iter()
        .chain(RELEASE_VERSION_FILES)
        .chain(["skills/vlie-cli/SKILL.md", "skills/vlie-mcp/SKILL.md"])
    {
        let text = fs::read_to_string(root.join(name)).unwrap();
        let text = text
            .replace("0.0.1", "1.0.0")
            .replace("vlie-skill-version: \"1.0.0\"", "vlie-skill-version: 1.0.0");
        write(root, name, &text).unwrap();
    }
    write(
        root,
        "CHANGELOG.md",
        "## [1.0.0] - 2026-12-31\n\nChanges.\n",
    )
    .unwrap();
    let local = "[[package]]\nname = \"vlie\"\nversion = \"1.0.0\"\n";
    let registry = "[[package]]\nname = \"serde\"\nversion = \"2.0.0\"\nsource = \"registry\"\n";
    write(root, "Cargo.lock", &format!("{local}{registry}")).unwrap();
    assert_reached_main_check(root);
    write(root, "Cargo.lock", &local.replace("1.0.0", "1.0.0-alpha")).unwrap();
    let result = check_prepare_current(root);
    assert_eq!(result.status, ExitCode::FAILURE, "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("don't carry the workspace version 1.0.0: Cargo.lock"),
        "{error}"
    );
    write(root, "Cargo.lock", registry).unwrap();
    let result = check_prepare_current(root);
    assert_eq!(result.status, ExitCode::FAILURE, "{result:?}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("Cargo.lock names no crate of the workspace"),
        "{error}"
    );
}
