// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::dependabot::{SupportedFiles, message, scope};
use super::{annotation, check_message, check_signoffs, described};
use vlie_xtask_core::workspace::workspace_root;

/// What the repository's own `.github/dependabot.yml` allows.
fn supported() -> SupportedFiles {
    let root = workspace_root().expect("the workspace");
    SupportedFiles::load(&root).expect("the Dependabot configuration")
}

#[test]
fn closing_and_partial_changes() {
    let title = "fix(resolve): accept qualified interface defaults";
    let check = |trailers: &str| {
        check_message(
            title,
            &format!("Review direct interfaces.\n\n{trailers}"),
            2,
        )
    };
    assert!(check("Closes #1\nRefs: #1").is_empty());
    assert!(check("Refs: #1").is_empty());
    assert_eq!(
        check("Closes #2\nRefs: #1"),
        ["List each closed issue in the Refs trailer as well."]
    );
}

/// GitHub ends a workflow command at a line break and reads `%` as an escape.
#[test]
fn an_error_reaches_the_annotation_whole() {
    let error = anyhow::anyhow!("100% refused\r\nby policy").context("running gh");
    assert_eq!(
        annotation(&described(&error)),
        "::error::running gh: 100%25 refused%0D%0Aby policy"
    );
}

#[test]
fn rejects_long_title_or_body() {
    let long_title = format!("fix(cli): {}", "x".repeat(60));
    assert!(!check_message(&long_title, "Summary.\n\nRefs: #1", 1234).is_empty());
    let long_body = format!("{}\n\nRefs: #1", "x".repeat(321));
    assert!(!check_message("fix(cli): input", &long_body, 2).is_empty());
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.no-hooks",
        ])
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn requires_the_author_signoff_on_each_commit() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    git(root, &["init", "-q"]);
    git(root, &["commit", "--allow-empty", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    git(
        root,
        &["commit", "--allow-empty", "-qsm", "fix(cli): signed"],
    );
    let signed = git(root, &["rev-parse", "HEAD"]);
    assert!(check_signoffs(&base, &signed, root).unwrap().is_empty());
    git(
        root,
        &["commit", "--allow-empty", "-qm", "fix(cli): unsigned"],
    );
    let head = git(root, &["rev-parse", "HEAD"]);
    let problems = check_signoffs(&base, &head, root).unwrap();
    assert_eq!(
        problems,
        [format!(
            "{}: missing Signed-off-by trailer for the commit author.",
            &head[..12]
        )]
    );
}

const REPOSITORY: &str = "vlie-dev/vlie";

/// A trusted update with one commit and one changed file.
struct Update {
    pr: Value,
    commit: Value,
    file: Value,
}

impl Update {
    fn new() -> Self {
        let head = "a".repeat(40);
        Update {
            pr: json!({
                "number": 241, "state": "open", "commits": 1, "changed_files": 1,
                "user": {"login": "dependabot[bot]", "type": "Bot"},
                "head": {"sha": head, "repo": {"full_name": REPOSITORY}},
                "base": {"ref": "main", "repo": {"full_name": REPOSITORY}},
            }),
            commit: json!({
                "sha": head, "author": {"login": "dependabot[bot]"},
                "committer": {"login": "web-flow"},
                "commit": {"verification": {"verified": true}},
            }),
            file: json!({"filename": "editors/vscode/package-lock.json", "status": "modified"}),
        }
    }

    fn validate(&self) -> anyhow::Result<Vec<String>> {
        scope(
            &self.pr,
            REPOSITORY,
            &supported(),
            std::slice::from_ref(&self.commit),
            std::slice::from_ref(&self.file),
        )
    }

    fn rejection(&self) -> String {
        self.validate().unwrap_err().to_string()
    }

    /// The prepared text, which must itself pass the check.
    fn prepared(&self) -> Value {
        let prepared = message(241, &self.validate().unwrap());
        let problems = check_message(
            prepared["title"].as_str().unwrap(),
            prepared["body"].as_str().unwrap(),
            241,
        );
        assert!(problems.is_empty(), "{problems:?}");
        prepared
    }
}

#[test]
fn prepares_conventional_text_from_a_verified_dependency_update() {
    assert_eq!(
        Update::new().prepared()["title"],
        "build(deps): update VS Code dependencies"
    );
}

#[test]
fn rejects_an_unverified_commit_or_a_changed_head() {
    let mut update = Update::new();
    update.commit["commit"]["verification"]["verified"] = json!(false);
    assert!(update.rejection().contains("verified"));
    update.commit["commit"]["verification"]["verified"] = json!(true);
    update.pr["head"]["sha"] = json!("b".repeat(40));
    assert!(update.rejection().contains("reviewed head"));
}

#[test]
fn prepares_text_for_a_verified_workflow_update() {
    for path in [
        ".github/workflows/ci.yml",
        ".github/workflows/release.yaml",
        ".github/actions/upload-files/action.yml",
    ] {
        let mut update = Update::new();
        update.file["filename"] = json!(path);
        assert_eq!(
            update.prepared()["title"],
            "build(deps): update GitHub Actions dependencies",
            "{path}"
        );
    }
}

#[test]
fn prepares_text_for_the_maven_test_project() {
    let mut update = Update::new();
    update.file["filename"] = json!("editors/vscode/test/e2e/maven/pom.xml");
    update.prepared();
}

#[test]
fn rejects_a_new_workflow() {
    let mut update = Update::new();
    update.file["filename"] = json!(".github/workflows/new.yml");
    update.file["status"] = json!("added");
    assert!(update.rejection().contains("outside the supported"));
}

#[test]
fn rejects_other_paths_or_forks() {
    for path in [
        ".github/dependabot.yml",
        ".github/workflows/nested/ci.yml",
        "src/main.rs",
        "pom.xml",
    ] {
        let mut update = Update::new();
        update.file["filename"] = json!(path);
        assert!(
            update.rejection().contains("outside the supported"),
            "{path}"
        );
    }
    let mut update = Update::new();
    update.pr["head"]["repo"]["full_name"] = json!("fork/vlie");
    assert!(update.rejection().contains("this repository"));
}

/// Every folder with a lock file or an action gets updates, and every update
/// is accepted, so neither Dependabot nor the check can miss one.
#[test]
fn dependabot_updates_every_locked_package_and_action() {
    let root = workspace_root().expect("the workspace");
    let tracked = git(&root, &["ls-files"]);
    let supported = supported();
    let mut checked = 0;
    for path in tracked.lines() {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let manifest = match name {
            "Cargo.lock" => "Cargo.toml",
            "package-lock.json" => "package.json",
            "action.yml" => "action.yml",
            _ => continue,
        };
        // A fixture is read by a test and built by nobody.
        if folder.split('/').any(|part| part == "fixtures") {
            continue;
        }
        checked += 1;
        for name in [name, manifest] {
            let path = format!("{folder}/{name}");
            let path = path.trim_start_matches('/');
            assert!(supported.contains(path), "{path} gets no accepted update");
        }
    }
    assert!(checked > 5, "only {checked} files were checked");
    for path in [
        "crates/frontend/vlie-hir-queries/Cargo.toml",
        "editors/zed/Cargo.lock",
    ] {
        assert!(supported.contains(path), "{path}");
    }
    let members = crate::verify::graph::workspace_member_dirs(&root).expect("workspace members");
    for member in members {
        let path = format!("{member}/Cargo.toml");
        assert!(supported.contains(&path), "{path} gets no accepted update");
    }
}

#[test]
fn the_configuration_alone_decides_what_an_update_changes() {
    let files = SupportedFiles::parse(
        r#"
version: 2
updates:
  - package-ecosystem: npm
    directories: ["/web"]
  - package-ecosystem: github-actions
    directories: ["/", "/.github/actions/*"]
"#,
        &[],
    )
    .expect("a configuration");
    for path in [
        "web/package.json",
        "web/package-lock.json",
        ".github/workflows/ci.yml",
        ".github/actions/setup/action.yml",
    ] {
        assert!(files.contains(path), "{path}");
    }
    for path in [
        "package.json",
        "web/src/package.json",
        "Cargo.lock",
        ".github/actions/setup/run.mjs",
        ".github/actions/a/b/action.yml",
    ] {
        assert!(!files.contains(path), "{path}");
    }
    let cargo = SupportedFiles::parse(
        "updates: [{package-ecosystem: cargo, directories: [/, /standalone]}]",
        &[
            "crates/frontend/example".to_owned(),
            "tests/crates/example-tests".to_owned(),
        ],
    )
    .expect("a Cargo configuration");
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/frontend/example/Cargo.toml",
        "tests/crates/example-tests/Cargo.toml",
        "standalone/Cargo.toml",
        "standalone/Cargo.lock",
    ] {
        assert!(cargo.contains(path), "{path}");
    }
    for path in [
        "crates/example/Cargo.toml",
        "crates/frontend/example/Cargo.lock",
        "crates/frontend/example/fixtures/Cargo.toml",
        "tests/crates/other/Cargo.toml",
        "standalone/other/Cargo.toml",
    ] {
        assert!(!cargo.contains(path), "{path}");
    }
    let unknown = "updates: [{package-ecosystem: gomod, directories: [/]}]";
    assert!(SupportedFiles::parse(unknown, &[]).is_err());
}
