// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public contribution checks against scratch Git and GitHub fixtures.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode};

use clap::Parser;
use serde_json::{Value, json};
use vlie_xtask_verify::contribution::{self, CheckContributionArgs};

const CHILD: &str = "VLIE_CONTRIBUTION_CHILD";
const RESULT: &str = "VLIE_CONTRIBUTION_RESULT=";
const REPOSITORY: &str = "vlie-dev/vlie";

fn public_child() -> bool {
    let Some(arguments) = std::env::var_os(CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: CheckContributionArgs,
    }
    let result = contribution::run(&Cli::parse_from(arguments).args).unwrap();
    writeln!(std::io::stdout(), "{RESULT}{}", result == ExitCode::SUCCESS).unwrap();
    true
}

fn call(root: &Path, event: &Value, normalize: bool, fake_github: bool) -> (bool, String) {
    let arguments = if normalize {
        vec!["check-contribution", "--normalize-dependabot"]
    } else {
        vec!["check-contribution"]
    };
    let event_path = root.join("event.json");
    std::fs::write(&event_path, serde_json::to_string(event).unwrap()).unwrap();
    let test = std::thread::current();
    let name = test.name().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", name, "--nocapture"])
        .current_dir(root)
        .env(CHILD, serde_json::to_string(&arguments).unwrap())
        .env("GITHUB_EVENT_PATH", event_path)
        .env("GITHUB_REPOSITORY", REPOSITORY);
    if fake_github {
        // No real GitHub credentials or executable are available to this child.
        command
            .env("PATH", root.join("bin"))
            .env("VLIE_TEST_STUB_MODE", "contribution-gh")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_ENTERPRISE_TOKEN");
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let result = stdout
        .lines()
        .find_map(|line| line.strip_prefix(RESULT))
        .unwrap();
    (
        result.parse().unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn problems(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("::error::"))
        .map(|line| {
            line.replace("%0D", "\r")
                .replace("%0A", "\n")
                .replace("%25", "%")
        })
        .collect()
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

fn normal_event(title: &str, body: &str, number: u64, base: &str, head: &str) -> Value {
    json!({"pull_request": {"title": title, "body": body, "number": number,
        "base": {"sha": base}, "head": {"sha": head}, "user": {"login": "contributor", "type": "User"}}})
}

fn signed_fixture() -> (tempfile::TempDir, String, String) {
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
    (repo, base, signed)
}

fn check_message(title: &str, body: &str, number: u64) -> Vec<String> {
    let (repo, base, head) = signed_fixture();
    let event = normal_event(title, body, number, &base, &head);
    let (success, output) = call(repo.path(), &event, false, false);
    let problems = problems(&output);
    assert_eq!(success, problems.is_empty(), "{output}");
    problems
}

#[test]
fn closing_and_partial_changes() {
    if public_child() {
        return;
    }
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

#[test]
fn rejects_long_title_or_body() {
    if public_child() {
        return;
    }
    let long_title = format!("fix(cli): {}", "x".repeat(60));
    assert!(!check_message(&long_title, "Summary.\n\nRefs: #1", 1234).is_empty());
    let long_body = format!("{}\n\nRefs: #1", "x".repeat(321));
    assert!(!check_message("fix(cli): input", &long_body, 2).is_empty());
}

#[test]
fn requires_the_author_signoff_on_each_commit() {
    if public_child() {
        return;
    }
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
    let event = normal_event(
        "fix(cli): signed",
        "Review change.\n\nRefs: #1",
        2,
        &base,
        &signed,
    );
    let (success, output) = call(root, &event, false, false);
    assert!(success, "{output}");
    assert!(problems(&output).is_empty());
    git(
        root,
        &["commit", "--allow-empty", "-qm", "fix(cli): unsigned"],
    );
    let head = git(root, &["rev-parse", "HEAD"]);
    let event = normal_event(
        "fix(cli): signed",
        "Review change.\n\nRefs: #1",
        2,
        &base,
        &head,
    );
    let (success, output) = call(root, &event, false, false);
    assert!(!success);
    let problems = problems(&output);
    assert_eq!(
        problems,
        [format!(
            "{}: missing Signed-off-by trailer for the commit author.",
            &head[..12]
        )]
    );
}

fn github_fixture(configuration: &str, manifest: &str) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    for directory in [".github", "bin"] {
        std::fs::create_dir_all(root.join(directory)).unwrap();
    }
    std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
    std::fs::write(root.join(".github/dependabot.yml"), configuration).unwrap();
    vlie_test_support::copy_executable(
        crate::test_stub(),
        root.join(format!("bin/gh{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    repo
}

fn live_configuration() -> (String, String) {
    let root = crate::support::repo_root().unwrap();
    (
        std::fs::read_to_string(root.join(".github/dependabot.yml")).unwrap(),
        std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
    )
}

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
                "title": "Bump dependency", "body": "",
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

    fn files(&self, files: &[Value], configuration: &str, manifest: &str) -> anyhow::Result<Value> {
        let repo = github_fixture(configuration, manifest);
        let root = repo.path();
        let mut pr = self.pr.clone();
        pr["changed_files"] = json!(files.len());
        for (name, value) in [
            ("pr.json", pr.clone()),
            ("commits.json", json!([[self.commit.clone()]])),
            ("files.json", json!([files])),
        ] {
            std::fs::write(root.join(name), serde_json::to_string(&value).unwrap()).unwrap();
        }
        let (success, output) = call(root, &json!({"inputs": {"pull_request": 241}}), true, true);
        if !success {
            anyhow::bail!("{}", problems(&output).join("\n"));
        }
        let prepared: Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("patch.json")).unwrap())
                .unwrap();
        // The text that the real normalization command prepared must itself
        // pass the real contribution check on the verified fixture.
        pr["title"] = prepared["title"].clone();
        pr["body"] = prepared["body"].clone();
        std::fs::write(root.join("pr.json"), serde_json::to_string(&pr).unwrap()).unwrap();
        let (success, output) = call(root, &json!({"pull_request": pr}), false, true);
        assert!(success, "{output}");
        assert!(problems(&output).is_empty());
        Ok(prepared)
    }

    fn validate(&self) -> anyhow::Result<Value> {
        let (configuration, manifest) = live_configuration();
        self.files(std::slice::from_ref(&self.file), &configuration, &manifest)
    }

    fn rejection(&self) -> String {
        self.validate().unwrap_err().to_string()
    }
    fn prepared(&self) -> Value {
        self.validate().unwrap()
    }
}

/// GitHub ends a workflow command at a line break and reads `%` as an escape.
#[test]
fn an_error_reaches_the_annotation_whole() {
    if public_child() {
        return;
    }
    let (configuration, manifest) = live_configuration();
    let repo = github_fixture(&configuration, &manifest);
    std::fs::write(
        repo.path().join("gh-error"),
        "100% refused\r\nby policy (HTTP 400)",
    )
    .unwrap();
    let (success, output) = call(
        repo.path(),
        &json!({"inputs": {"pull_request": 241}}),
        true,
        true,
    );
    assert!(!success);
    assert!(output.lines().any(|line| line == "::error::GitHub API request failed for repos/vlie-dev/vlie/pulls/241: 100%25 refused%0D%0Aby policy (HTTP 400)"), "{output}");
}

#[test]
fn prepares_conventional_text_from_a_verified_dependency_update() {
    if public_child() {
        return;
    }
    assert_eq!(
        Update::new().prepared()["title"],
        "build(deps): update VS Code dependencies"
    );
}

#[test]
fn rejects_an_unverified_commit_or_a_changed_head() {
    if public_child() {
        return;
    }
    let mut update = Update::new();
    update.commit["commit"]["verification"]["verified"] = json!(false);
    assert!(update.rejection().contains("verified"));
    update.commit["commit"]["verification"]["verified"] = json!(true);
    update.pr["head"]["sha"] = json!("b".repeat(40));
    assert!(update.rejection().contains("reviewed head"));
}

#[test]
fn prepares_text_for_a_verified_workflow_update() {
    if public_child() {
        return;
    }
    for path in [
        ".github/workflows/ci.yml",
        ".github/workflows/release.yaml",
        ".github/actions/save-compiler-cache/action.yml",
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
    if public_child() {
        return;
    }
    let mut update = Update::new();
    update.file["filename"] = json!("editors/vscode/test/e2e/maven/pom.xml");
    update.prepared();
}

#[test]
fn rejects_a_new_workflow() {
    if public_child() {
        return;
    }
    let mut update = Update::new();
    update.file["filename"] = json!(".github/workflows/new.yml");
    update.file["status"] = json!("added");
    assert!(update.rejection().contains("outside the supported"));
}

#[test]
fn rejects_other_paths_or_forks() {
    if public_child() {
        return;
    }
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
/// is accepted by the contribution command's actual configured scope.
#[test]
fn dependabot_updates_every_locked_package_and_action() {
    if public_child() {
        return;
    }
    let root = crate::support::repo_root().unwrap();
    let tracked = git(&root, &["ls-files"]);
    let mut checked = 0;
    let mut files = Vec::new();
    for path in tracked.lines() {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let manifest = match name {
            "Cargo.lock" => "Cargo.toml",
            "package-lock.json" => "package.json",
            "action.yml" => "action.yml",
            _ => continue,
        };
        if folder.split('/').any(|part| part == "fixtures") {
            continue;
        }
        checked += 1;
        for name in [name, manifest] {
            let path = format!("{folder}/{name}");
            files.push(json!({"filename": path.trim_start_matches('/'), "status": "modified"}));
        }
    }
    assert!(checked > 5, "only {checked} files were checked");
    for path in [
        "crates/frontend/vlie-hir-queries/Cargo.toml",
        "editors/zed/Cargo.lock",
    ] {
        files.push(json!({"filename": path, "status": "modified"}));
    }
    let manifest: toml::Table =
        toml::from_str(&std::fs::read_to_string(root.join("Cargo.toml")).unwrap()).unwrap();
    for member in manifest["workspace"]["members"].as_array().unwrap() {
        let member = member.as_str().unwrap();
        files.push(json!({"filename": format!("{member}/Cargo.toml"), "status": "modified"}));
    }
    let (configuration, manifest) = live_configuration();
    Update::new()
        .files(&files, &configuration, &manifest)
        .unwrap();
}

#[test]
fn the_configuration_alone_decides_what_an_update_changes() {
    if public_child() {
        return;
    }
    let configuration = r#"
version: 2
updates:
  - package-ecosystem: npm
    directories: ["/web"]
  - package-ecosystem: github-actions
    directories: ["/", "/.github/actions/*"]
"#;
    let manifest = "[workspace]\nmembers = []\n";
    let check = |configuration: &str, manifest: &str, path: &str| {
        Update::new().files(
            &[json!({"filename": path, "status": "modified"})],
            configuration,
            manifest,
        )
    };
    for path in [
        "web/package.json",
        "web/package-lock.json",
        ".github/workflows/ci.yml",
        ".github/actions/setup/action.yml",
    ] {
        assert!(check(configuration, manifest, path).is_ok(), "{path}");
    }
    for path in [
        "package.json",
        "web/src/package.json",
        "Cargo.lock",
        ".github/actions/setup/run.mjs",
        ".github/actions/a/b/action.yml",
    ] {
        assert!(
            check(configuration, manifest, path)
                .unwrap_err()
                .to_string()
                .contains("outside the supported"),
            "{path}"
        );
    }
    let cargo = "updates: [{package-ecosystem: cargo, directories: [/, /standalone]}]";
    let manifest =
        "[workspace]\nmembers = [\"crates/frontend/example\", \"tests/crates/example-tests\"]\n";
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/frontend/example/Cargo.toml",
        "tests/crates/example-tests/Cargo.toml",
        "standalone/Cargo.toml",
        "standalone/Cargo.lock",
    ] {
        assert!(check(cargo, manifest, path).is_ok(), "{path}");
    }
    for path in [
        "crates/example/Cargo.toml",
        "crates/frontend/example/Cargo.lock",
        "crates/frontend/example/fixtures/Cargo.toml",
        "tests/crates/other/Cargo.toml",
        "standalone/other/Cargo.toml",
    ] {
        assert!(
            check(cargo, manifest, path)
                .unwrap_err()
                .to_string()
                .contains("outside the supported"),
            "{path}"
        );
    }
    let unknown = "updates: [{package-ecosystem: gomod, directories: [/]}]";
    assert!(check(unknown, manifest, "Cargo.toml").is_err());
}
