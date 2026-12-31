// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Release command integration tests using temporary Git repositories.

use super::xtask;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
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

#[test]
fn release_workflow_tag_check_rejects_already_tagged_and_reused_versions() {
    for (tags, status) in [
        ("v0.0.2\n", 1),
        ("v0.0.2-pre-alpha\n", 1),
        // Tags outside the release policy hold the number as well.
        ("v0.0.2-rc.1\n", 1),
        ("v0.0.2+build.7\n", 1),
        ("v0.0.1\nunrelated\n", 0),
    ] {
        let mut child = Command::new(xtask())
            .args(["release-version", "0.0.2-pre-alpha", "check-tags"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(tags.as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(status), "tags={tags:?}");
        if status != 0 {
            assert!(String::from_utf8_lossy(&result.stderr).contains("reuses numeric version"));
        }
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
    let jobs = r#"[{"jobs": [{"name": "Code checks / Clippy", "conclusion": "success"}, {"name": "Tests / vlie-hir", "conclusion": "success"}]}]"#;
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

#[test]
fn release_version_check_milestone_requires_unique_closed_milestone() {
    for (payload, expected_status, expected_err) in [
        (
            r#"[[{"title":"v0.0.5-pre-alpha","state":"closed","open_issues":0}]]"#,
            0,
            None,
        ),
        (
            r#"[[{"title":"v0.0.5-pre-alpha","state":"open","open_issues":0}]]"#,
            1,
            Some("is not closed"),
        ),
        (
            r#"[[{"title":"v0.0.4-pre-alpha","state":"closed","open_issues":0}]]"#,
            1,
            Some("Expected one milestone named v0.0.5-pre-alpha"),
        ),
        (
            r#"[[{"title":"v0.0.5-pre-alpha","state":"closed","open_issues":2}]]"#,
            1,
            Some("has open issues"),
        ),
        (
            r#"[[{"title":"v0.0.5-pre-alpha","state":"closed","open_issues":0}],[{"title":"v0.0.5-pre-alpha","state":"closed","open_issues":0}]]"#,
            1,
            Some("found 2"),
        ),
    ] {
        let mut child = Command::new(xtask())
            .args(["release-version", "0.0.5-pre-alpha", "check-milestone"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(expected_status), "{payload}");
        if let Some(err) = expected_err {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(err),
                "{payload}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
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
        (
            "editors/neovim/lua/vlie/version.lua",
            "return \"0.0.1\"\n",
        ),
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
    for (text, stage) in [
        ("0.0.2-pre-alpha", "pre-alpha"),
        ("0.1.0-alpha", "alpha"),
        ("0.1.1-alpha", "alpha"),
        ("0.22.0-beta", "beta"),
        ("0.23.0-rc", "rc"),
        ("1.0.0", "stable"),
    ] {
        for (field, expected) in [
            ("stage", stage),
            ("numeric", text.split('-').next().unwrap()),
            (
                "prerelease",
                if stage == "stable" { "false" } else { "true" },
            ),
            ("npm_tag", if stage == "stable" { "latest" } else { "next" }),
        ] {
            let result = Command::new(xtask())
                .args(["release-version", text, field])
                .output()
                .unwrap();
            assert!(result.status.success());
            assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
        }
    }
}
