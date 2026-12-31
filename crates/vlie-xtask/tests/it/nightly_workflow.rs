// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the nightly workflow, the parts that it calls, and the commands that
//! publish and delete nightly builds.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Output};

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
#[cfg(unix)]
use serde_json::json;

use crate::support::repo_root;
#[cfg(unix)]
use crate::support::{prepend_path, sha256_hex};
#[cfg(unix)]
use vlie_test_support::write_executable;

/// The parts that run what `binaries.yml` built.
const REUSE: [&str; 7] = [
    "corpora",
    "corpus",
    "oracle",
    "lsp-budgets",
    "memory",
    "kotlin-probes",
    "first-use",
];
/// The jobs of the channel, which run after the report.
const CHANNEL: [&str; 4] = ["decide", "package-nightly", "attest-nightly", "publish-nightly"];
/// The parts whose failure doesn't stop the publication: the comparisons with
/// the compilers and the performance measurements.
#[cfg(unix)]
const MAY_FAIL: [&str; 6] = [
    "corpora",
    "oracle",
    "lsp-budgets",
    "kotlin-probes",
    "first-use",
    "memory",
];

fn read(name: &str) -> Result<String> {
    let path = repo_root()?.join(format!(".github/workflows/{name}.yml"));
    fs::read_to_string(&path).with_context(|| path.display().to_string())
}

fn parse(name: &str) -> Result<Value> {
    Ok(oneyaml::from_str(&read(name)?)?)
}

fn jobs(workflow: &Value) -> Result<BTreeMap<&str, &Value>> {
    Ok(workflow["jobs"]
        .as_object()
        .context("jobs")?
        .iter()
        .map(|(name, job)| (name.as_str(), job))
        .collect())
}

fn needs(job: &Value) -> BTreeSet<&str> {
    match &job["needs"] {
        Value::String(name) => BTreeSet::from([name.as_str()]),
        names => names
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect(),
    }
}

fn steps(job: &Value) -> impl Iterator<Item = &Value> {
    job["steps"].as_array().into_iter().flatten()
}

fn uses<'a>(step: &'a Value) -> &'a str {
    step["uses"].as_str().unwrap_or_default()
}

fn condition(job: &Value) -> &str {
    job["if"].as_str().unwrap_or_default()
}

#[test]
fn the_report_and_the_tracking_issue_cover_every_part() -> Result<()> {
    let nightly = parse("nightly")?;
    let jobs = jobs(&nightly)?;
    let parts: BTreeSet<&str> = jobs
        .keys()
        .copied()
        .filter(|name| !CHANNEL.contains(name) && !["report", "track"].contains(name))
        .collect();
    assert_eq!(needs(jobs["report"]), parts);
    let mut decided = parts;
    decided.insert("report");
    assert_eq!(needs(jobs["decide"]), decided);
    let mut tracked = decided;
    tracked.extend(CHANNEL);
    assert_eq!(needs(jobs["track"]), tracked);
    for name in ["report", "decide", "track"] {
        assert!(condition(jobs[name]).contains("!cancelled()"), "{name}");
    }
    Ok(())
}

#[test]
fn dependencies_are_checked_on_a_night_without_new_commits() -> Result<()> {
    let nightly = parse("nightly")?;
    let jobs = jobs(&nightly)?;
    let policies = jobs["policies"];
    assert_eq!(condition(policies), "${{ !cancelled() }}");
    assert_eq!(policies["with"]["dependencies"], true);
    for (name, job) in jobs {
        if job["uses"].is_string() && name != "policies" {
            assert!(
                condition(job).contains("needs.gate.outputs.run == 'true'"),
                "{name}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_night_builds_each_release_binary_once() -> Result<()> {
    let nightly = parse("nightly")?;
    let nightly_jobs = jobs(&nightly)?;
    let binaries = &nightly_jobs["binaries"]["with"];
    assert_eq!(binaries["release"], "all");
    assert_eq!(binaries["tools"], true);

    for name in REUSE {
        let text = read(name)?;
        for build in ["cargo build", "cargo run", "rustup"] {
            assert!(!text.contains(build), "{name} runs `{build}`");
        }
        let workflow = parse(name)?;
        let triggers = &workflow["on"];
        let standalone =
            |trigger: &str| triggers[trigger]["inputs"]["standalone"]["default"].clone();
        assert_eq!(standalone("workflow_call"), false, "{name}");
        assert_eq!(standalone("workflow_dispatch"), true, "{name}");
        let jobs = jobs(&workflow)?;
        assert_eq!(condition(jobs["binaries"]), "inputs.standalone", "{name}");
        assert_eq!(jobs["binaries"]["with"]["release"], "Linux", "{name}");
        // GitHub skips a job behind the skipped `binaries` unless its condition
        // calls a status function.
        for (job, value) in &jobs {
            if *job != "binaries" && !needs(value).is_empty() {
                assert!(condition(value).contains("!cancelled()"), "{name}/{job}");
            }
        }
        if name != "corpora" {
            assert!(text.contains("name: release-binaries-Linux"), "{name}");
        }
        if let Some(call) = nightly_jobs.get(name) {
            assert!(call["with"]["standalone"].is_null(), "{name}");
        }
    }
    Ok(())
}

#[test]
fn the_extension_manifest_is_fuzzed_once() -> Result<()> {
    let nightly = parse("nightly")?;
    assert_eq!(nightly["jobs"]["code-checks"]["with"]["fuzz"], false);
    assert!(read("fuzz")?.contains("- target: extension_manifest"));
    Ok(())
}

/// Figures compare only between machines of one class.
#[test]
fn every_benchmark_names_its_class_of_runner() -> Result<()> {
    for name in ["lsp-budgets", "memory", "kotlin-probes"] {
        let workflow = parse(name)?;
        for (job, value) in jobs(&workflow)? {
            let mut measures = steps(value)
                .filter_map(|step| step["run"].as_str())
                .filter(|run| run.contains("bench"));
            let Some(run) = measures.next() else {
                continue;
            };
            assert!(run.starts_with("mise run bench:"), "{name}/{job}: {run}");
            assert_eq!(
                value["env"]["VLIE_BENCH_RUNNER_CLASS"],
                format!("github-hosted-{}", value["runs-on"].as_str().unwrap_or("")),
                "{name}/{job}"
            );
        }
        // The memory benchmark prints its report, and the others write theirs.
        assert_eq!(read(name)?.contains("tee"), name == "memory", "{name}");
    }
    Ok(())
}

#[test]
fn macos_and_windows_run_the_same_file_operation_tests() -> Result<()> {
    let platforms = parse("platforms")?;
    let jobs = jobs(&platforms)?;
    assert_eq!(jobs["macos-lsp"]["runs-on"], "macos-15");
    assert_eq!(jobs["macos-lsp"]["steps"], jobs["windows-lsp"]["steps"]);
    assert!(steps(jobs["macos-lsp"]).any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("--test it path_map::"))
    }));
    Ok(())
}

#[test]
fn only_the_decision_on_main_opens_the_channel() -> Result<()> {
    let nightly = parse("nightly")?;
    let jobs = jobs(&nightly)?;
    assert_eq!(
        condition(jobs["decide"]),
        "${{ !cancelled() && github.ref == 'refs/heads/main' && needs.gate.outputs.run == 'true' }}"
    );
    // The decision comes from the tested command alone.
    let outputs = &jobs["decide"]["outputs"];
    assert_eq!(outputs["publish"], "${{ steps.decide.outputs.publish }}");
    let decide = steps(jobs["decide"])
        .find(|step| step["id"] == "decide")
        .context("the decision")?;
    assert_eq!(decide["run"], "mise run nightly:decide");
    assert_eq!(decide["env"]["NEEDS_JSON"], "${{ toJSON(needs) }}");
    assert_eq!(
        condition(jobs["package-nightly"]),
        "${{ !cancelled() && needs.decide.outputs.publish == 'true' }}"
    );
    assert_eq!(needs(jobs["package-nightly"]), BTreeSet::from(["decide"]));
    for (job, before) in [
        ("attest-nightly", "package-nightly"),
        ("publish-nightly", "attest-nightly"),
    ] {
        assert!(needs(jobs[job]).contains(before), "{job}");
        assert_eq!(
            condition(jobs[job]),
            format!("${{{{ !cancelled() && needs.{before}.result == 'success' }}}}")
        );
    }
    let publish = steps(jobs["publish-nightly"])
        .find(|step| step["name"] == "Publish")
        .context("the publication")?;
    assert_eq!(publish["env"]["FAILED"], "${{ needs.decide.outputs.failed }}");
    assert!(condition(jobs["track"]).contains("github.ref == 'refs/heads/main'"));
    Ok(())
}

#[test]
fn one_job_writes_to_the_repository_and_it_compiles_nothing() -> Result<()> {
    let nightly = parse("nightly")?;
    let mut writers = BTreeMap::new();
    let mut scopes: Vec<(&str, &Value)> = vec![("workflow", &nightly["permissions"])];
    let jobs = jobs(&nightly)?;
    scopes.extend(jobs.iter().map(|(name, job)| (*name, &job["permissions"])));
    for (name, permissions) in scopes {
        for (scope, access) in permissions.as_object().into_iter().flatten() {
            ensure!(access == "read" || access == "write", "{name}: {access}");
            if access == "write" {
                writers.entry(scope.as_str()).or_insert(vec![]).push(name);
            }
        }
    }
    let expected = BTreeMap::from([
        ("attestations", vec!["attest-nightly"]),
        ("contents", vec!["publish-nightly"]),
        ("id-token", vec!["attest-nightly"]),
        ("issues", vec!["track"]),
    ]);
    assert_eq!(writers, expected);

    let publish = jobs["publish-nightly"];
    for step in steps(publish) {
        let run = step["run"].as_str().unwrap_or_default();
        assert!(!run.contains("cargo") && !run.contains("rustup"), "{run}");
        assert!(!uses(step).contains("setup-xtask"));
        // The token stays out of every step that doesn't call the API.
        assert_eq!(
            step["env"]["GH_TOKEN"].is_string(),
            run.contains("nightly:"),
            "{step}"
        );
    }
    Ok(())
}

/// The installers verify that this file attested a build, not one it calls.
#[test]
fn the_nightly_workflow_itself_attests_every_file() -> Result<()> {
    let nightly = parse("nightly")?;
    let jobs = jobs(&nightly)?;
    let attest = steps(jobs["attest-nightly"])
        .find(|step| uses(step).starts_with("actions/attest-build-provenance@"))
        .context("the attestation")?;
    assert_eq!(attest["with"]["subject-checksums"], "dist/SHA256SUMS");
    for script in ["install.sh", "install.ps1"] {
        let text = fs::read_to_string(repo_root()?.join(script))?;
        assert!(text.contains("nightly.yml"), "{script}");
    }
    Ok(())
}

#[cfg(unix)]
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A folder with a `gh` that answers from files and logs what it is asked.
#[cfg(unix)]
struct GitHub {
    dir: tempfile::TempDir,
}

#[cfg(unix)]
impl GitHub {
    fn new(releases: &[(u64, &str)], tags: &[(&str, &str)]) -> Result<Self> {
        let github = Self {
            dir: tempfile::tempdir()?,
        };
        write_executable(
            github.path("gh"),
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$STUB/log"
case "$*" in
  *"--input -"*) cat >> "$STUB/sent"; echo >> "$STUB/sent"; echo '{"number": 7}' ;;
  "api --method DELETE "*) ;;
  *"/releases?"*) cat "$STUB/releases" ;;
  *"/git/matching-refs/tags/nightly-"*) cat "$STUB/refs" ;;
  *"/issues?"*) cat "$STUB/issues" ;;
  "release create "* | "label create "*) ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#,
        )?;
        let releases = releases.iter().map(|(id, tag)| {
            json!({"id": id, "tag_name": tag, "draft": false, "prerelease": true})
        });
        let refs = tags.iter().map(|(tag, commit)| {
            json!({"ref": format!("refs/tags/{tag}"), "object": {"sha": commit, "type": "commit"}})
        });
        github.answer("releases", releases.collect())?;
        github.answer("refs", refs.collect())?;
        github.answer("issues", Vec::new())?;
        Ok(github)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A list comes as pages, and the items are split over two of them.
    fn answer(&self, name: &str, mut items: Vec<Value>) -> Result<()> {
        let rest = items.split_off(items.len() / 2);
        Ok(fs::write(self.path(name), json!([items, rest]).to_string())?)
    }

    fn xtask(&self, arguments: &[&str]) -> Result<Output> {
        Ok(Command::new(crate::xtask())
            .arg("nightly")
            .args(arguments)
            .env("PATH", prepend_path(self.dir.path())?)
            .env("STUB", self.dir.path())
            .env("GITHUB_REPOSITORY", "vlie-dev/vlie")
            .env("GITHUB_SHA", COMMIT)
            .env("GITHUB_REF", "refs/heads/main")
            .env("GITHUB_SERVER_URL", "https://github.com")
            .env("GITHUB_RUN_ID", "42")
            .env("GITHUB_OUTPUT", self.path("outputs"))
            .env_remove("GITHUB_STEP_SUMMARY")
            .env_remove("FAILED")
            .output()?)
    }

    /// What `nightly decide` sets for the parts of `nightly.yml`, all of which
    /// passed except `failed`.
    fn decide(&self, failed: &[(&str, &str)]) -> Result<(String, String)> {
        let nightly = parse("nightly")?;
        let mut parts: serde_json::Map<String, Value> = needs(jobs(&nightly)?["decide"])
            .into_iter()
            .map(|part| (part.to_owned(), json!({"result": "success"})))
            .collect();
        for (part, result) in failed {
            let part = parts.get_mut(*part).with_context(|| format!("no part {part}"))?;
            part["result"] = json!(result);
        }
        fs::write(self.path("outputs"), "")?;
        succeeded(&self.xtask(&["decide", "--needs", &Value::Object(parts).to_string()])?)?;
        let outputs = fs::read_to_string(self.path("outputs"))?;
        let output = |name: &str| {
            let mut lines = outputs.lines();
            let value = lines.find_map(|line| line.strip_prefix(&format!("{name}=")));
            value.map(str::to_owned).with_context(|| format!("no output {name}"))
        };
        Ok((output("publish")?, output("failed")?))
    }

    fn log(&self) -> String {
        fs::read_to_string(self.path("log")).unwrap_or_default()
    }

    /// What was deleted, in order.
    fn deleted(&self) -> Vec<String> {
        self.log()
            .lines()
            .filter_map(|line| line.strip_prefix("api --method DELETE repos/vlie-dev/vlie/"))
            .map(str::to_owned)
            .collect()
    }
}

#[cfg(unix)]
fn succeeded(output: &Output) -> Result<()> {
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn prune_deletes_only_nightly_builds_past_the_newest_seven() -> Result<()> {
    let days = [
        "20261220", "20261221", "20261222", "20261223", "20261224", "20261225", "20261228",
        "20261229", "20261231",
    ];
    let nightly: Vec<String> = days.iter().map(|day| format!("nightly-{day}")).collect();
    let others = [
        "v0.0.1-pre-alpha",
        "v1.0.0",
        "v20260101",
        "nightly-20260101-rc",
        "nightly-2026010",
        "prenightly-20260101",
        "nightly-latest",
    ];
    let releases: Vec<(u64, &str)> = (1..)
        .zip(others.into_iter().chain(nightly.iter().map(String::as_str)))
        .collect();
    let mut tags: Vec<(&str, &str)> = releases.iter().map(|(_, tag)| (*tag, COMMIT)).collect();
    tags.push(("nightly-20250101", COMMIT));

    let github = GitHub::new(&releases, &tags)?;
    succeeded(&github.xtask(&["prune", "--keep", "7", "--dry-run"])?)?;
    assert!(github.deleted().is_empty());
    succeeded(&github.xtask(&["prune", "--keep", "7"])?)?;
    assert_eq!(
        github.deleted(),
        [
            "releases/9",
            "releases/8",
            "git/refs/tags/nightly-20261220",
            "git/refs/tags/nightly-20261221",
            "git/refs/tags/nightly-20250101",
        ]
    );

    let few = GitHub::new(&releases[..10], &tags)?;
    succeeded(&few.xtask(&["prune", "--keep", "7"])?)?;
    assert!(few.deleted().is_empty());
    assert!(!few.xtask(&["prune", "--keep", "0"])?.status.success());
    assert!(!few.xtask(&["prune"])?.status.success());
    Ok(())
}

/// The report fails with every part, so it is red whenever one is.
#[cfg(unix)]
#[test]
fn only_a_comparison_or_a_measurement_may_fail() -> Result<()> {
    let github = GitHub::new(&[(1, "v1.0.0")], &[])?;
    let yes = |failed: &str| ("true".to_owned(), failed.to_owned());
    let no = ("false".to_owned(), String::new());
    assert_eq!(github.decide(&[])?, yes(""));
    // A figure outside its limit fails the report alone.
    assert_eq!(github.decide(&[("report", "failure")])?, yes("report=failed"));

    let nightly = parse("nightly")?;
    for part in needs(jobs(&nightly)?["report"]) {
        for (result, name) in [
            ("failure", "failed"),
            ("cancelled", "cancelled"),
            ("skipped", "skipped"),
        ] {
            let decision = github.decide(&[(part, result), ("report", "failure")])?;
            let expected = if MAY_FAIL.contains(&part) {
                yes(&format!("{part}={name} report=failed"))
            } else {
                no.clone()
            };
            assert_eq!(decision, expected, "{part}: {result}");
        }
    }

    let all: Vec<_> = MAY_FAIL.map(|part| (part, "failure")).to_vec();
    assert_eq!(github.decide(&all)?.0, "true");
    let with_tests = [&all[..], &[("build-and-test", "failure")]].concat();
    assert_eq!(github.decide(&with_tests)?, no);
    Ok(())
}

/// A commit whose night failed runs again, and has its build already.
#[cfg(unix)]
#[test]
fn a_commit_gets_one_nightly_build() -> Result<()> {
    let tag = "nightly-20261230";
    let failed = [("corpora", "failure"), ("report", "failure")];
    let same = GitHub::new(&[(1, tag)], &[(tag, COMMIT)])?;
    assert_eq!(same.decide(&failed)?.0, "false");
    let other = GitHub::new(&[(1, tag)], &[(tag, "fedcba9876543210")])?;
    assert_eq!(other.decide(&failed)?.0, "true");
    Ok(())
}

/// The files of a nightly build, as `nightly package` writes them.
#[cfg(unix)]
fn packages(directory: &Path) -> Result<()> {
    fs::create_dir(directory)?;
    let info = json!({"build_id": "nightly+20261231.g0123456789ab", "commit": COMMIT});
    fs::write(directory.join("build-info.json"), info.to_string())?;
    fs::write(directory.join("vlie-1.2.3-darwin-x64.tar.gz"), "archive")?;
    let mut sums = String::new();
    for name in ["build-info.json", "vlie-1.2.3-darwin-x64.tar.gz"] {
        let digest = sha256_hex(&directory.join(name))?;
        sums.push_str(&format!("{digest}  {name}\n"));
    }
    Ok(fs::write(directory.join("SHA256SUMS"), sums)?)
}

#[cfg(unix)]
#[test]
fn publish_creates_a_prerelease_of_the_commit_once() -> Result<()> {
    let tag = "nightly-20261231";
    let publish = |github: &GitHub| -> Result<Output> {
        let dist = github.path("dist");
        if !dist.exists() {
            packages(&dist)?;
        }
        github.xtask(&["publish", dist.to_str().context("path")?])
    };
    let github = GitHub::new(&[(1, "v1.0.0"), (2, "nightly-20261230")], &[])?;
    succeeded(&publish(&github)?)?;
    let log = github.log();
    let create = log
        .lines()
        .find(|line| line.starts_with("release create"))
        .context("no release")?;
    assert!(create.starts_with(&format!("release create {tag} ")), "{create}");
    for part in [
        "/dist/SHA256SUMS",
        "/dist/build-info.json",
        "/dist/vlie-1.2.3-darwin-x64.tar.gz",
        &format!("--target {COMMIT}"),
        "--prerelease",
    ] {
        assert!(create.contains(part), "{create}");
    }
    assert!(!log.contains("--latest"), "{log}");
    assert!(github.deleted().is_empty());

    // The same commit again changes nothing, and another one is refused.
    let same = GitHub::new(&[(2, tag)], &[(tag, COMMIT)])?;
    succeeded(&publish(&same)?)?;
    let other = GitHub::new(&[(2, tag)], &[(tag, "fedcba9876543210")])?;
    let refused = publish(&other)?;
    assert!(!refused.status.success());
    let message = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(
        message.contains("nightly-20261231 is the build of fedcba9876543210"),
        "{message}"
    );
    for github in [&same, &other] {
        assert!(!github.log().contains("release create"));
        assert!(github.deleted().is_empty());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn the_release_names_the_parts_that_failed() -> Result<()> {
    let github = GitHub::new(&[], &[])?;
    let dist = github.path("dist");
    packages(&dist)?;
    let publish = |failed: &str| {
        github.xtask(&["publish", dist.to_str().context("path")?, "--failed", failed])
    };
    assert!(!publish("build-and-test=failed")?.status.success());
    assert_eq!(github.log(), "");
    succeeded(&publish("corpora=failed report=failed")?)?;
    let log = github.log();
    for part in [
        "- `corpora`: failed",
        "https://github.com/vlie-dev/vlie/actions/runs/42",
    ] {
        assert!(log.contains(part), "{log}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn publish_refuses_another_branch_and_changed_files() -> Result<()> {
    let github = GitHub::new(&[], &[])?;
    let dist = github.path("dist");
    packages(&dist)?;
    let dist_argument = dist.to_str().context("path")?;
    let branch = ["publish", dist_argument, "--reference", "refs/heads/topic"];
    assert!(!github.xtask(&branch)?.status.success());
    fs::write(dist.join("vlie-1.2.3-darwin-x64.tar.gz"), "tampered")?;
    assert!(!github.xtask(&["publish", dist_argument])?.status.success());
    assert_eq!(github.log(), "");
    Ok(())
}

#[cfg(unix)]
#[test]
fn one_issue_is_open_while_the_nightly_run_fails() -> Result<()> {
    let failed = r#"{"fuzz":{"result":"failure"},"guide":{"result":"success"}}"#;
    let passed = r#"{"fuzz":{"result":"success"},"guide":{"result":"skipped"}}"#;
    let track = |github: &GitHub, needs: &str| -> Result<Vec<String>> {
        succeeded(&github.xtask(&["track", "--needs", needs])?)?;
        let sent = fs::read_to_string(github.path("sent")).unwrap_or_default();
        assert!(!sent.contains('@'), "{sent}");
        Ok(github
            .log()
            .lines()
            .filter(|line| line.contains("--input -"))
            .filter_map(|line| line.split(' ').find(|word| word.starts_with("repos/")))
            .map(str::to_owned)
            .collect())
    };

    let first = GitHub::new(&[], &[])?;
    assert_eq!(track(&first, failed)?, ["repos/vlie-dev/vlie/issues"]);
    let sent: Value = serde_json::from_str(&fs::read_to_string(first.path("sent"))?)?;
    assert_eq!(sent["labels"], json!(["nightly-failure"]));
    let body = sent["body"].as_str().context("the text")?;
    assert!(body.contains("| `fuzz` | failed |"), "{body}");
    assert!(!body.contains("guide"), "{body}");
    assert!(body.contains("https://github.com/vlie-dev/vlie/actions/runs/42"));

    let open = || -> Result<GitHub> {
        let github = GitHub::new(&[], &[])?;
        github.answer("issues", vec![json!({"number": 12})])?;
        Ok(github)
    };
    let comment = "repos/vlie-dev/vlie/issues/12/comments";
    assert_eq!(track(&open()?, failed)?, [comment]);
    let green = open()?;
    assert_eq!(
        track(&green, passed)?,
        [comment, "repos/vlie-dev/vlie/issues/12"]
    );
    assert!(fs::read_to_string(green.path("sent"))?.contains(r#""state":"closed""#));
    assert!(track(&GitHub::new(&[], &[])?, passed)?.is_empty());
    Ok(())
}
