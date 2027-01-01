// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs the commands that decide on, publish, delete, and track nightly builds
//! against a `gh` that answers from files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use vlie_test_support::write_executable;

use super::{jobs, needs, parse};
use crate::support::{prepend_path, sha256_hex};

/// The parts whose failure doesn't stop the publication: the comparisons with
/// the compilers, the performance measurements, the coverage reports and the
/// fuzzing.
const MAY_FAIL: [&str; 8] = [
    "corpora",
    "coverage",
    "oracle",
    "lsp-budgets",
    "kotlin-probes",
    "first-use",
    "fuzz",
    "memory",
];

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// A folder with a `gh` that answers from files and logs what it is asked.
struct GitHub {
    dir: tempfile::TempDir,
}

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
  "api --method DELETE "*)
    if [ -e "$STUB/no-deletion" ]; then echo "gh: Forbidden (HTTP 403)" >&2; exit 1; fi ;;
  *"/releases?"*) cat "$STUB/releases" ;;
  *"/git/matching-refs/tags/nightly-"*) cat "$STUB/refs" ;;
  *"/issues?"*) cat "$STUB/issues" ;;
  "release create "* | "label create "*) ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#,
        )?;
        let releases = releases.iter().map(
            |(id, tag)| json!({"id": id, "tag_name": tag, "draft": false, "prerelease": true}),
        );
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
        Ok(fs::write(
            self.path(name),
            json!([items, rest]).to_string(),
        )?)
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
    /// passed except `failed`. The report names `from` for its failures.
    fn decide(&self, failed: &[(&str, &str)], from: &str) -> Result<(String, String)> {
        let nightly = parse("nightly")?;
        let mut parts: serde_json::Map<String, Value> = needs(jobs(&nightly)?["decide"])
            .into_iter()
            .map(|part| (part.to_owned(), json!({"result": "success"})))
            .collect();
        for (part, result) in failed {
            let part = parts
                .get_mut(*part)
                .with_context(|| format!("no part {part}"))?;
            part["result"] = json!(result);
        }
        parts["report"]["outputs"] = json!({"failed": from});
        fs::write(self.path("outputs"), "")?;
        succeeded(&self.xtask(&["decide", "--needs", &Value::Object(parts).to_string()])?)?;
        Ok((self.output("publish")?, self.output("failed")?))
    }

    /// The output that the last command set.
    fn output(&self, name: &str) -> Result<String> {
        let outputs = fs::read_to_string(self.path("outputs"))?;
        let mut lines = outputs.lines();
        let value = lines.find_map(|line| line.strip_prefix(&format!("{name}=")));
        value
            .map(str::to_owned)
            .with_context(|| format!("no output {name}"))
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

fn succeeded(output: &Output) -> Result<()> {
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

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

/// The report fails with every part, and names the ones that its failures come
/// from.
#[test]
fn only_a_comparison_a_measurement_or_the_fuzzing_may_fail() -> Result<()> {
    let github = GitHub::new(&[(1, "v1.0.0")], &[])?;
    let yes = |failed: &str| ("true".to_owned(), failed.to_owned());
    let no = ("false".to_owned(), String::new());
    assert_eq!(github.decide(&[], "")?, yes(""));
    // A figure outside its limit fails the report alone.
    let report = [("report", "failure")];
    assert_eq!(github.decide(&report, "memory")?, yes("memory=failed"));
    // It fails for itself, or for a test, or it broke before it named a part.
    for from in ["report", "memory report", "guide memory", ""] {
        assert_eq!(github.decide(&report, from)?, no, "{from}");
    }
    for result in ["cancelled", "skipped"] {
        assert_eq!(github.decide(&[("report", result)], "")?, no, "{result}");
    }

    let nightly = parse("nightly")?;
    for part in needs(jobs(&nightly)?["report"]) {
        for (result, name) in [
            ("failure", "failed"),
            ("cancelled", "cancelled"),
            ("skipped", "skipped"),
        ] {
            let decision = github.decide(&[(part, result), ("report", "failure")], part)?;
            let expected = if MAY_FAIL.contains(&part) {
                yes(&format!("{part}={name}"))
            } else {
                no.clone()
            };
            assert_eq!(decision, expected, "{part}: {result}");
        }
    }

    let all: Vec<_> = MAY_FAIL.map(|part| (part, "failure")).to_vec();
    assert_eq!(github.decide(&all, "")?.0, "true");
    let with_tests = [&all[..], &[("build-and-test", "failure")]].concat();
    assert_eq!(github.decide(&with_tests, "")?, no);
    Ok(())
}

/// What the report writes about a night decides the publication: a measurement,
/// a comparison or the fuzzing may fail, and a report that can't vouch for the
/// run stops it.
#[test]
fn a_broken_report_stops_the_publication_and_a_missed_budget_does_not() -> Result<()> {
    let nightly = parse("nightly")?;
    // The memory was measured, and the other figures failed with their jobs.
    let failed = MAY_FAIL.into_iter().filter(|part| *part != "memory");
    let failed: Vec<_> = failed.map(|part| (part, "failure")).collect();
    let mut night: serde_json::Map<String, Value> = needs(jobs(&nightly)?["report"])
        .into_iter()
        .map(|part| (part.to_owned(), json!({"result": "success", "outputs": {}})))
        .collect();
    night["gate"]["outputs"]["run"] = json!("true");
    for (part, result) in &failed {
        night[*part]["result"] = json!(result);
    }
    let night = Value::Object(night).to_string();
    let memory = json!({
        "kind": "memory", "label": "nightly", "gated": true,
        "conditions": {
            "revision": "0123456789ab", "profile": "release", "machine": "linux x86_64, 4 cores",
            "runner_class": "hosted", "cpu_model": "EPYC", "jobs": "auto", "cache": "warm",
            "load": "0.50"
        },
        "projects": [{"name": "p", "language": "java", "figures": [{
            "name": "peak_rss", "unit": "bytes", "samples": [3000.0],
            "budget": {"limit": 2000.0, "inclusive": true}
        }]}]
    });

    let decide = |needs: &str, spoil: &dyn Fn(&Path) -> Result<()>| -> Result<(String, String)> {
        let github = GitHub::new(&[(1, "v1.0.0")], &[])?;
        let artifacts = github.path("artifacts");
        fs::create_dir_all(artifacts.join("memory-budgets"))?;
        fs::write(
            artifacts.join("memory-budgets/memory.json"),
            memory.to_string(),
        )?;
        spoil(&artifacts)?;
        fs::write(github.path("outputs"), "")?;
        let out = github.path("report");
        let report = github.xtask(&[
            "report",
            "--needs",
            needs,
            "--artifacts",
            artifacts.to_str().context("path")?,
            "--out",
            out.to_str().context("path")?,
        ])?;
        assert_eq!(report.status.code(), Some(1));
        assert!(out.join("perf-snapshot.json").is_file());
        let from = github.output("failed")?;
        let results = [&failed[..], &[("report", "failure")]].concat();
        Ok((github.decide(&results, &from)?.0, from))
    };
    let parts = "corpora coverage first-use fuzz kotlin-probes lsp-budgets memory oracle";
    let sound = |_: &Path| Ok(());
    assert_eq!(
        decide(&night, &sound)?,
        ("true".to_owned(), parts.to_owned())
    );

    let broken = ("false".to_owned(), format!("{parts} report"));
    let cache = |artifacts: &Path| -> Result<()> {
        fs::create_dir(artifacts.join("cache-use-build"))?;
        Ok(fs::write(artifacts.join("cache-use-build/a.json"), "{")?)
    };
    assert_eq!(decide(&night, &cache)?, broken);
    // The job passed, so what it uploaded should be there and sound.
    let malformed = |artifacts: &Path| -> Result<()> {
        Ok(fs::write(
            artifacts.join("memory-budgets/memory.json"),
            "{",
        )?)
    };
    let missing = |artifacts: &Path| -> Result<()> {
        Ok(fs::rename(
            artifacts.join("memory-budgets"),
            artifacts.join("other"),
        )?)
    };
    let unreadable = |artifacts: &Path| -> Result<()> {
        fs::remove_dir_all(artifacts)?;
        Ok(fs::write(artifacts, "")?)
    };
    let others = "corpora coverage first-use fuzz kotlin-probes lsp-budgets oracle report";
    for spoil in [
        &malformed as &dyn Fn(&Path) -> Result<()>,
        &missing,
        &unreadable,
    ] {
        assert_eq!(
            decide(&night, spoil)?,
            ("false".to_owned(), others.to_owned())
        );
    }
    assert_eq!(decide("{", &sound)?.0, "false");
    Ok(())
}

/// A commit whose night failed runs again, and has its build already.
#[test]
fn a_commit_gets_one_nightly_build() -> Result<()> {
    let tag = "nightly-20261230";
    let failed = [("corpora", "failure"), ("report", "failure")];
    let same = GitHub::new(&[(1, tag)], &[(tag, COMMIT)])?;
    assert_eq!(same.decide(&failed, "corpora")?.0, "false");
    let other = GitHub::new(&[(1, tag)], &[(tag, "fedcba9876543210")])?;
    assert_eq!(other.decide(&failed, "corpora")?.0, "true");
    Ok(())
}

/// The build was published, and the deletion after it failed. The next night
/// runs on the same commit, publishes nothing, and deletes what is left.
#[test]
fn a_failed_deletion_is_made_up_for_on_the_same_commit() -> Result<()> {
    let names: Vec<String> = (20..=28)
        .map(|day| format!("nightly-202612{day}"))
        .collect();
    let releases: Vec<(u64, &str)> = (1..).zip(names.iter().map(String::as_str)).collect();
    let mut tags: Vec<_> = names
        .iter()
        .map(|tag| (tag.as_str(), "fedcba9876543210"))
        .collect();
    tags[8].1 = COMMIT;
    let github = GitHub::new(&releases, &tags)?;
    let prune = ["prune", "--keep", "7"];

    fs::write(github.path("no-deletion"), "")?;
    assert!(!github.xtask(&prune)?.status.success());
    fs::remove_file(github.path("no-deletion"))?;
    fs::remove_file(github.path("log"))?;

    assert_eq!(github.decide(&[], "")?.0, "false");
    succeeded(&github.xtask(&prune)?)?;
    let deleted = github.deleted();
    assert_eq!(deleted[..2], ["releases/2", "releases/1"]);
    assert_eq!(deleted.len(), 4, "{deleted:?}");
    Ok(())
}

/// The files of a nightly build, as `nightly package` writes them.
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
    assert!(
        create.starts_with(&format!("release create {tag} ")),
        "{create}"
    );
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

#[test]
fn the_release_names_the_parts_that_failed() -> Result<()> {
    let github = GitHub::new(&[], &[])?;
    let dist = github.path("dist");
    packages(&dist)?;
    let publish = |failed: &str| {
        github.xtask(&[
            "publish",
            dist.to_str().context("path")?,
            "--failed",
            failed,
        ])
    };
    assert!(!publish("build-and-test=failed")?.status.success());
    assert_eq!(github.log(), "");
    assert!(!publish("report=failed")?.status.success());
    succeeded(&publish("corpora=failed fuzz=cancelled")?)?;
    let log = github.log();
    for part in [
        "- `corpora`: failed",
        "- `fuzz`: cancelled",
        "https://github.com/vlie-dev/vlie/actions/runs/42",
    ] {
        assert!(log.contains(part), "{log}");
    }
    Ok(())
}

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
