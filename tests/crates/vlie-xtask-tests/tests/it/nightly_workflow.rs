// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the nightly workflow and the parts that it calls. `channel` runs the
//! commands that publish and delete nightly builds.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

use crate::support::repo_root;

#[cfg(unix)]
mod channel;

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
const CHANNEL: [&str; 5] = [
    "decide",
    "package-nightly",
    "attest-nightly",
    "publish-nightly",
    "prune-nightly",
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

fn uses(step: &Value) -> &str {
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
    for required in [
        "binaries",
        "debug-binaries",
        "determinism",
        "server-editors",
    ] {
        assert!(parts.contains(required), "{required}");
    }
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
        for build in ["cargo build", "cargo run"] {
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
            for run in steps(value).filter_map(|step| step["run"].as_str()) {
                // Allocation contracts run debug tests, with their own Rust
                // toolchain. The benchmark jobs reuse the release binaries.
                if name == "memory" && *job == "allocation-contracts" {
                    assert!(!run.contains("--release") && !run.contains("--profile"));
                } else {
                    assert!(!run.contains("rustup"), "{name}/{job} installs Rust");
                }
            }
            if *job != "binaries" && !needs(value).is_empty() {
                assert!(condition(value).contains("!cancelled()"), "{name}/{job}");
            }
        }
        if name != "corpora" {
            assert!(text.contains("name: release-binaries-Linux"), "{name}");
        }
        if name == "memory" {
            let allocation = jobs["allocation-contracts"];
            assert!(steps(allocation).any(|step| {
                step["run"].as_str().is_some_and(|run| {
                    run.contains("cargo nextest run")
                        && run.contains("nightly-allocations")
                        && run.contains("nightly_kotlin_string_concat")
                        && run.contains("nightly_plugin_annotation_prefilter")
                })
            }));
        }
        if let Some(call) = nightly_jobs.get(name) {
            assert!(call["with"]["standalone"].is_null(), "{name}");
        }
    }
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
    let commands = steps(jobs["macos-lsp"])
        .filter_map(|step| step["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for (package, case) in [
        ("vlie-runtime-tests", "filesystem_handle_contract::"),
        ("vlie-analysis-tests", "configuration_diagnostics::"),
        ("vlied-tests", "output_path_spellings::"),
        ("vlie-ide-tests", "transaction_target_spellings::"),
        ("vlie-lsp-tests", "handler_file_ops::"),
    ] {
        assert!(
            commands
                .lines()
                .any(|line| line.contains(package) && line.contains(case)),
            "{package} {case}"
        );
    }
    assert!(!commands.contains("--lib"));
    assert_eq!(
        jobs["linux-ipc"]["if"],
        "github.workflow == 'Test: Platforms'"
    );
    assert!(steps(jobs["macos-lsp"]).any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("-p vlie-project-tests --test it path_map::"))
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
    // It learns there whose failure that of the report is.
    let report = jobs["report"];
    assert_eq!(
        report["outputs"]["failed"],
        "${{ steps.report.outputs.failed }}"
    );
    let written = steps(report)
        .find(|step| step["id"] == "report")
        .context("the report")?;
    assert!(
        written["run"]
            .to_string()
            .contains("mise run nightly:report ")
    );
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
    assert_eq!(
        publish["env"]["FAILED"],
        "${{ needs.decide.outputs.failed }}"
    );
    assert!(condition(jobs["track"]).contains("github.ref == 'refs/heads/main'"));
    Ok(())
}

/// A build that is published already skips the publication, but not the deletion
/// that failed after it.
#[test]
fn older_builds_are_deleted_whether_or_not_one_is_published() -> Result<()> {
    let nightly = parse("nightly")?;
    let jobs = jobs(&nightly)?;
    let prune = jobs["prune-nightly"];
    assert_eq!(
        needs(prune),
        BTreeSet::from(["gate", "debug-binaries", "publish-nightly"])
    );
    assert_eq!(
        condition(prune),
        "${{ !cancelled() && github.ref == 'refs/heads/main' && needs.gate.outputs.run == 'true' \
         && needs.debug-binaries.result == 'success' }}"
    );
    let commands: Vec<_> = jobs
        .iter()
        .flat_map(|(name, job)| steps(job).map(move |step| (*name, step)))
        .filter(|(_, step)| step["run"].to_string().contains("nightly:prune"))
        .map(|(name, step)| (name, step["run"].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(
        commands,
        [("prune-nightly", "mise run nightly:prune --keep 7")]
    );
    Ok(())
}

#[test]
fn the_jobs_that_write_to_the_repository_compile_nothing() -> Result<()> {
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
        ("contents", vec!["prune-nightly", "publish-nightly"]),
        ("id-token", vec!["attest-nightly"]),
        ("issues", vec!["track"]),
    ]);
    assert_eq!(writers, expected);

    for step in steps(jobs["publish-nightly"]).chain(steps(jobs["prune-nightly"])) {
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

/// REQ-7079, REQ-9401: the corpus workflow runs both on the nightly schedule
/// behind the new-commit gate and on manual dispatch, and never in PR CI.
#[test]
fn corpora_runs_nightly_behind_the_commit_gate_and_never_in_pr_ci() -> Result<()> {
    let nightly = parse("nightly")?;
    let schedule = nightly["on"]["schedule"]
        .as_array()
        .context("nightly schedule")?;
    assert!(
        schedule.iter().any(|entry| entry["cron"] == "0 1 * * *"),
        "expected nightly cron 0 1 * * *, got {schedule:?}"
    );
    assert!(nightly["on"].get("workflow_dispatch").is_some());

    let nightly_jobs = jobs(&nightly)?;
    let corpora_call = nightly_jobs["corpora"];
    assert_eq!(corpora_call["uses"], "./.github/workflows/corpora.yml");
    assert!(
        condition(corpora_call).contains("needs.gate.outputs.run == 'true'"),
        "corpora must stay behind the new-commit gate"
    );

    let corpora = parse("corpora")?;
    assert!(corpora["on"].get("workflow_call").is_some());
    assert!(corpora["on"].get("workflow_dispatch").is_some());
    let corpora_jobs = jobs(&corpora)?;
    for lang in ["java", "kotlin", "mixed"] {
        let job = corpora_jobs[lang];
        assert_eq!(job["uses"], "./.github/workflows/corpus.yml");
        assert_eq!(job["with"]["language"], lang);
    }

    let corpus = parse("corpus")?;
    assert!(corpus["on"].get("workflow_call").is_some());
    assert!(corpus["on"].get("workflow_dispatch").is_some());
    assert_eq!(
        corpus["on"]["workflow_dispatch"]["inputs"]["language"]["options"],
        serde_json::json!(["java", "kotlin", "mixed"])
    );

    let ci = read("ci")?;
    for forbidden in ["corpus.yml", "corpora.yml", "check-corpus"] {
        assert!(!ci.contains(forbidden), "ci.yml must not run {forbidden}");
    }
    Ok(())
}
