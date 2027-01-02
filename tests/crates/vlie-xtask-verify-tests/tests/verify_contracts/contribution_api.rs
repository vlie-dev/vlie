// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contribution checks via the same event, Git, and GitHub boundaries as the command.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_test_mocks::xtask_github::ScriptedGitHub;
use vlie_xtask_core::github::{GitHub, Response};
use vlie_xtask_verify::contribution::{self, DependencyPolicy, Report};

const REPOSITORY: &str = "vlie-dev/vlie";
const PR_ENDPOINT: &str = "repos/vlie-dev/vlie/pulls/241";

fn problems(report: &Report) -> Vec<String> {
    report
        .annotations
        .iter()
        .map(|line| {
            line.strip_prefix("::error::")
                .unwrap()
                .replace("%0D", "\r")
                .replace("%0A", "\n")
                .replace("%25", "%")
        })
        .collect()
}

fn response(value: &Value) -> anyhow::Result<Response> {
    Ok(Response {
        success: true,
        stdout: serde_json::to_vec(value).unwrap(),
        stderr: Vec::new(),
    })
}

fn normal_event(title: &str, body: &str, number: u64, base: &str, head: &str) -> Value {
    json!({"pull_request": {"title": title, "body": body, "number": number,
        "base": {"sha": base}, "head": {"sha": head}, "user": {"login": "contributor", "type": "User"}}})
}

type GitRequest = (Vec<String>, Option<String>);

fn human(event: &Value, outputs: Vec<anyhow::Result<String>>) -> (Report, Vec<GitRequest>) {
    let mut script = ScriptedCalls::new(outputs);
    let report = contribution::check_event_with::<ScriptedGitHub>(
        event,
        false,
        || unreachable!("human contribution uses no GitHub client"),
        || unreachable!("human contribution uses no dependency policy"),
        |args, input| {
            script
                .call((
                    args.iter().map(|arg| (*arg).to_owned()).collect(),
                    input.map(str::to_owned),
                ))
                .expect("prescribed Git response")
        },
    );
    (report, script.calls().to_vec())
}

fn check_message(title: &str, body: &str, number: u64) -> Vec<String> {
    let base = "a".repeat(40);
    let head = "b".repeat(40);
    let event = normal_event(title, body, number, &base, &head);
    let (report, _) = human(
        &event,
        vec![
            Ok(format!(
                "{head}\0author@example.invalid\0fix(cli): signed\n\0"
            )),
            Ok("Signed-off-by: Author <author@example.invalid>\n".to_owned()),
        ],
    );
    problems(&report)
}

fn policy_fixture(configuration: &str, manifest: &str) -> MemoryFileSystem {
    let mut fs = MemoryFileSystem::default();
    fs.put_file("repo/.github/dependabot.yml", configuration);
    fs.put_file("repo/Cargo.toml", manifest);
    fs
}

fn bot(
    fs: &MemoryFileSystem,
    transport: &ScriptedGitHub,
    event: &Value,
    normalize: bool,
) -> Report {
    contribution::check_event_with(
        event,
        normalize,
        || Ok(GitHub::with_transport(REPOSITORY, transport)),
        || DependencyPolicy::load_with(Path::new("repo"), fs),
        |_, _| unreachable!("verified bot contribution never reads local Git"),
    )
}

fn live_configuration() -> (String, String) {
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
    (
        std::fs::read_to_string(root.join(".github/dependabot.yml")).unwrap(),
        std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
    )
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

#[test]
fn rejects_long_title_or_body() {
    let long_title = format!("fix(cli): {}", "x".repeat(60));
    assert!(!check_message(&long_title, "Summary.\n\nRefs: #1", 1234).is_empty());
    let long_body = format!("{}\n\nRefs: #1", "x".repeat(321));
    assert!(!check_message("fix(cli): input", &long_body, 2).is_empty());
}

#[test]
fn requires_the_author_signoff_on_each_commit() {
    let base = "a".repeat(40);
    let signed = "b".repeat(40);
    let unsigned = "c".repeat(40);
    let message = "Subject\n\nSigned-off-by: Author <author@example.invalid>\n";
    let event = normal_event(
        "fix(cli): signed",
        "Review change.\n\nRefs: #1",
        2,
        &base,
        &signed,
    );
    let first = format!("{signed}\0Author@EXAMPLE.invalid\0{message}\0");
    let (report, calls) = human(
        &event,
        vec![
            Ok(first.clone()),
            Ok("Signed-off-by: Author <author@example.invalid>\n".to_owned()),
        ],
    );
    assert!(report.annotations.is_empty());
    assert_eq!(
        calls[0],
        (
            [
                "log",
                "-z",
                "--format=%H%x00%ae%x00%B",
                &format!("{base}..{signed}"),
                "--"
            ]
            .map(str::to_owned)
            .to_vec(),
            None
        )
    );
    assert_eq!(
        calls[1],
        (
            ["interpret-trailers", "--parse"]
                .map(str::to_owned)
                .to_vec(),
            Some(message.to_owned())
        )
    );
    let event = normal_event(
        "fix(cli): signed",
        "Review change.\n\nRefs: #1",
        2,
        &base,
        &unsigned,
    );
    let (report, _) = human(
        &event,
        vec![
            Ok(format!(
                "{unsigned}\0author@example.invalid\0Other subject\n\0{first}"
            )),
            Ok("Signed-off-by: Another <different@example.invalid>\n".to_owned()),
            Ok("Signed-off-by: Author <author@example.invalid>\n".to_owned()),
        ],
    );
    assert_eq!(
        problems(&report),
        [format!(
            "{}: missing Signed-off-by trailer for the commit author.",
            &unsigned[..12]
        )]
    );
}

#[test]
fn malformed_event_or_git_commit_listing_is_refused_without_skipping_signoffs() {
    let sha = "a".repeat(40);
    let event = normal_event(
        "fix(cli): signed",
        "Review change.\nRefs: #1",
        2,
        &sha,
        &sha,
    );
    for malformed in [
        String::new(),
        format!("{sha}\0author@example.invalid"),
        "bad\0author@example.invalid\0body\0".to_owned(),
        format!("{sha}\0\0body\0"),
    ] {
        let (report, calls) = human(&event, vec![Ok(malformed)]);
        assert_eq!(
            problems(&report),
            ["Could not read the pull request commits"]
        );
        assert_eq!(calls.len(), 1);
    }
    let (report, _) = human(&event, vec![Err(anyhow::anyhow!("git log failed"))]);
    assert_eq!(problems(&report), ["git log failed"]);
    let (report, calls) = human(
        &normal_event(
            "fix(cli): signed",
            "Review change.\nRefs: #1",
            2,
            &"a".repeat(41),
            &sha,
        ),
        Vec::new(),
    );
    assert_eq!(problems(&report), ["Invalid pull request commit ID"]);
    assert!(calls.is_empty());
    let (report, calls) = human(&json!({}), Vec::new());
    assert_eq!(problems(&report), ["missing field `pull_request`"]);
    assert!(calls.is_empty());
    let long_sha = "b".repeat(64);
    let (report, _) = human(
        &normal_event(
            "fix(cli): signed",
            "Review change.\nRefs: #1",
            2,
            &long_sha,
            &long_sha,
        ),
        vec![
            Ok(format!("{long_sha}\0author@example.invalid\0body\0")),
            Ok("Signed-off-by: Author <author@example.invalid>".to_owned()),
        ],
    );
    assert!(report.annotations.is_empty());
}

#[test]
fn refs_must_be_the_last_non_signoff_trailer() {
    let checked = |body: &str| contribution::check_message("fix(cli): input", body, 1);
    for body in [
        "Summary.\nRefs: #1\nMore prose\nSigned-off-by: Author <a@b>",
        "Summary.\nSigned-off-by: Author <a@b>\nRefs: #1",
    ] {
        assert!(
            checked(body)
                .iter()
                .any(|message| message.contains("End the PR description"))
        );
    }
    assert!(
        checked("Summary.\nRefs: #1\nSigned-off-by: Author <a@b>\nSigned-off-by: Another <c@d>")
            .is_empty()
    );
}

#[test]
fn malformed_or_unreadable_event_document_fails_with_the_filename() {
    let mut fs = MemoryFileSystem::default();
    let path = Path::new("repo/event.json");
    let check = |fs: &MemoryFileSystem| {
        contribution::check_event_file_with::<ScriptedGitHub>(
            path,
            fs,
            false,
            || unreachable!(),
            || unreachable!(),
            |_, _| unreachable!(),
        )
    };
    assert!(format!("{:#}", check(&fs).err().unwrap()).contains("reading repo/event.json"));
    fs.put_file(path, b"invalid json");
    assert!(format!("{:#}", check(&fs).err().unwrap()).contains("parsing repo/event.json"));
    fs.put_file(path, br#"{"inputs":{"pull_request":241}}"#);
    assert_eq!(
        problems(&check(&fs).unwrap()),
        ["missing field `pull_request`"]
    );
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
        let fs = policy_fixture(configuration, manifest);
        let mut pr = self.pr.clone();
        pr["changed_files"] = json!(files.len());
        let transport = ScriptedGitHub::new([
            response(&pr),
            response(&json!([[self.commit]])),
            response(&json!([files])),
            response(&json!({})),
        ]);
        let report = bot(
            &fs,
            &transport,
            &json!({"inputs": {"pull_request": 241}}),
            true,
        );
        if !report.annotations.is_empty() {
            assert!(
                transport
                    .calls()
                    .iter()
                    .all(|call| !call.arguments.iter().any(|arg| arg == "PATCH"))
            );
            anyhow::bail!("{}", problems(&report).join("\n"));
        }
        assert_eq!(
            report.messages,
            ["Prepared squash text for Dependabot PR #241."]
        );
        let calls = transport.calls();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[0].path, PR_ENDPOINT);
        assert_eq!(calls[1].path, format!("{PR_ENDPOINT}/commits?per_page=100"));
        assert_eq!(calls[2].path, format!("{PR_ENDPOINT}/files?per_page=100"));
        assert_eq!(calls[3].path, PR_ENDPOINT);
        assert_eq!(calls[3].arguments, ["--method", "PATCH"]);
        let prepared: Value = serde_json::from_str(calls[3].input.as_deref().unwrap()).unwrap();
        // The text prepared by normalization also passes the verified contribution check.
        pr["title"] = prepared["title"].clone();
        pr["body"] = prepared["body"].clone();
        let checked = ScriptedGitHub::new([
            response(&pr),
            response(&json!([[self.commit]])),
            response(&json!([files])),
        ]);
        let report = bot(&fs, &checked, &json!({"pull_request": pr}), false);
        assert!(report.annotations.is_empty(), "{:?}", report.annotations);
        assert_eq!(checked.calls().len(), 3);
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

#[test]
fn an_error_reaches_the_annotation_whole() {
    let fs = MemoryFileSystem::default();
    let transport = ScriptedGitHub::new([Ok(Response {
        success: false,
        stdout: Vec::new(),
        stderr: b"100% refused\r\nby policy (HTTP 400)".to_vec(),
    })]);
    let report = bot(
        &fs,
        &transport,
        &json!({"inputs": {"pull_request": 241}}),
        true,
    );
    assert_eq!(
        report.annotations,
        [
            "::error::GitHub API request failed for repos/vlie-dev/vlie/pulls/241: 100%25 refused%0D%0Aby policy (HTTP 400)"
        ]
    );
    assert!(transport.delays().is_empty());
    assert_eq!(transport.calls().len(), 1);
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

/// Every tracked lock file and action has a configured update path.
#[test]
fn dependabot_updates_every_locked_package_and_action() {
    let root = vlie_xtask_core::workspace::workspace_root().unwrap();
    let tracked = vlie_xtask_core::workspace::git(&root, ["ls-files", "-z"]).unwrap();
    let mut checked = 0;
    let mut paths = BTreeSet::new();
    for path in std::str::from_utf8(&tracked)
        .unwrap()
        .split_terminator('\0')
    {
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
            paths.insert(
                format!("{folder}/{name}")
                    .trim_start_matches('/')
                    .to_owned(),
            );
        }
    }
    assert!(checked > 5, "only {checked} files were checked");
    for path in [
        "crates/frontend/vlie-hir-queries/Cargo.toml",
        "editors/zed/Cargo.lock",
    ] {
        paths.insert(path.to_owned());
    }
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let workspace: toml::Table = toml::from_str(&manifest).unwrap();
    for member in workspace["workspace"]["members"].as_array().unwrap() {
        paths.insert(format!("{}/Cargo.toml", member.as_str().unwrap()));
    }
    let files: Vec<_> = paths
        .into_iter()
        .map(|path| json!({"filename": path, "status": "modified"}))
        .collect();
    let (configuration, manifest) = live_configuration();
    Update::new()
        .files(&files, &configuration, &manifest)
        .unwrap();
}

#[test]
fn the_configuration_alone_decides_what_an_update_changes() {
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
#[test]
fn workflow_run_selects_one_matching_dependabot_head_and_avoids_redundant_patches() {
    let update = Update::new();
    let mut pr = update.pr;
    pr["title"] = json!("build(deps): update VS Code dependencies");
    pr["body"] = json!("Apply verified dependency update.\n\nRefs: #241");
    let (configuration, manifest) = live_configuration();
    let fs = policy_fixture(&configuration, &manifest);
    let event = json!({"workflow_run":{"head_branch":"dependabot/npm/example","head_sha":pr["head"]["sha"]}});
    let mut other = pr.clone();
    other["head"]["sha"] = json!("d".repeat(40));
    let transport = ScriptedGitHub::new([
        response(&json!([[other, pr]])),
        response(&pr),
        response(&json!([[update.commit]])),
        response(&json!([[update.file]])),
    ]);
    let report = bot(&fs, &transport, &event, true);
    assert!(report.annotations.is_empty(), "{:?}", report.annotations);
    assert_eq!(
        report.messages,
        ["Dependabot PR #241 already has valid squash text."]
    );
    let calls = transport.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(
        calls[0].path,
        "repos/vlie-dev/vlie/pulls?state=open&head=vlie-dev%3Adependabot%2Fnpm%2Fexample&per_page=100"
    );
    assert!(calls.iter().all(|call| call.input.is_none()));
    let transport = ScriptedGitHub::new([response(&json!([[other]]))]);
    let report = bot(&fs, &transport, &event, true);
    assert!(report.annotations.is_empty());
    assert_eq!(
        report.messages,
        ["No open Dependabot PR matches this CI run."]
    );
    assert_eq!(transport.calls().len(), 1);
    let transport = ScriptedGitHub::new([response(&json!([[pr, pr]]))]);
    let report = bot(&fs, &transport, &event, true);
    assert!(problems(&report)[0].contains("Expected one Dependabot PR"));
    assert_eq!(transport.calls().len(), 1);
}

#[test]
fn normalization_rejects_stale_heads_wrong_pr_numbers_and_repeated_list_entries() {
    let update = Update::new();
    let (configuration, manifest) = live_configuration();
    let fs = policy_fixture(&configuration, &manifest);
    let event = json!({"workflow_run":{"head_branch":"topic","head_sha":update.pr["head"]["sha"]}});
    let mut fetched = update.pr.clone();
    fetched["head"]["sha"] = json!("d".repeat(40));
    let transport = ScriptedGitHub::new([response(&json!([[update.pr]])), response(&fetched)]);
    let report = bot(&fs, &transport, &event, true);
    assert!(problems(&report)[0].contains("head changed"));
    assert_eq!(transport.calls().len(), 2);
    let mut wrong = update.pr.clone();
    wrong["number"] = json!(242);
    let transport = ScriptedGitHub::new([response(&wrong)]);
    let manual = json!({"inputs":{"pull_request":" 241 "}});
    let report = bot(&fs, &transport, &manual, true);
    assert!(problems(&report)[0].contains("PR number changed"));
    assert_eq!(transport.calls().len(), 1);
    for (commits, files, repeated) in [
        (
            vec![&update.commit, &update.commit],
            vec![&update.file],
            "repeats a commit",
        ),
        (
            vec![&update.commit],
            vec![&update.file, &update.file],
            "file listing repeats",
        ),
    ] {
        let mut pr = update.pr.clone();
        pr["commits"] = json!(commits.len());
        pr["changed_files"] = json!(files.len());
        let transport = ScriptedGitHub::new([
            response(&pr),
            response(&json!([commits])),
            response(&json!([files])),
        ]);
        assert!(problems(&bot(&fs, &transport, &manual, true))[0].contains(repeated));
        assert_eq!(transport.calls().len(), 3);
    }
    let transport = ScriptedGitHub::new([]);
    let report = bot(
        &fs,
        &transport,
        &json!({"inputs":{"pull_request":"bad"}}),
        true,
    );
    assert!(problems(&report)[0].contains("not a number"));
    assert!(transport.calls().is_empty());
}
