// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks how the CI workflows run the jobs `cargo xtask test-jobs` lists.

use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use crate::support::repo_root;

const TESTS: &str = ".github/workflows/build-and-test.yml";
const BINARIES: &str = ".github/workflows/binaries.yml";
const UPLOAD: &str = ".github/actions/upload-files";

fn read(path: &str) -> Result<String> {
    fs::read_to_string(repo_root()?.join(path)).with_context(|| path.to_owned())
}

fn jobs(path: &str) -> Result<Value> {
    let workflow: Value = oneyaml::from_str(&read(path)?)?;
    Ok(workflow["jobs"].clone())
}

fn steps(job: &Value) -> Result<&Vec<Value>> {
    job["steps"].as_array().context("the steps of a job")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The one step of `job` whose script contains `part`.
fn running<'a>(job: &'a Value, part: &str) -> Result<&'a Value> {
    let mut found = steps(job)?
        .iter()
        .filter(|step| text(step, "run").contains(part));
    let step = found
        .next()
        .with_context(|| format!("no step runs {part}"))?;
    assert!(found.next().is_none(), "two steps run {part}");
    Ok(step)
}

#[test]
fn each_crate_and_gold_topic_has_a_job_of_the_plan() -> Result<()> {
    let jobs = jobs(TESTS)?;
    let plan = text(running(&jobs["prepare"], "test-jobs/outputs")?, "run");
    assert!(plan.contains(r#"/outputs" >> "$GITHUB_OUTPUT""#), "{plan}");

    let test = &jobs["test"];
    assert_eq!(test["name"], "${{ matrix.crate }}");
    assert_eq!(
        test["strategy"]["matrix"]["include"],
        "${{ fromJSON(needs.prepare.outputs.crates) }}"
    );
    let run = text(running(test, "nextest run")?, "run");
    assert!(run.contains(r#"/nextest-$CRATE.tar.zst""#), "{run}");
    // The archive holds the crate's tests, and the job runs all of them.
    for part in ["--partition", "--filterset", "-E "] {
        assert!(!run.contains(part), "{run}");
    }

    let gold = &jobs["gold"];
    assert_eq!(gold["name"], "Gold ${{ matrix.topic }}");
    assert_eq!(
        gold["strategy"]["matrix"]["topic"],
        "${{ fromJSON(needs.prepare.outputs.topics) }}"
    );
    let run = text(running(gold, "/diagnostics\"\n")?, "run");
    assert!(run.contains("/test-jobs/gold/$TOPIC.txt"), "{run}");
    let run = text(running(&jobs["layers"], "/layers\"\n")?, "run");
    assert!(!run.contains("VLIE_GOLD_ONLY"), "{run}");

    for (name, empty) in [("test", "crates"), ("gold", "topics")] {
        assert_eq!(jobs[name]["strategy"]["fail-fast"], false, "{name}");
        let condition = text(&jobs[name], "if");
        // A matrix of no job is an error.
        let guard = format!("needs.prepare.outputs.{empty} != '[]'");
        assert!(condition.contains(&guard), "{name}: {condition}");
        assert_eq!(jobs[name]["timeout-minutes"], 60, "{name}");
    }
    Ok(())
}

/// The list that gives a crate its job also gives it an archive, and a job
/// downloads that one only.
#[test]
fn each_crate_job_downloads_the_archive_of_its_crate() -> Result<()> {
    let build = &jobs(BINARIES)?["debug"];
    let all = steps(build)?;
    let position = |found: &dyn Fn(&Value) -> bool| all.iter().position(found);
    let built = position(&|step| text(step, "run").contains("cargo nextest list"));
    let plan = running(build, "test-jobs \"${arguments[@]}\"")?;
    let run = text(plan, "run");
    assert!(
        run.contains(r#"--archives "$RUNNER_TEMP/archives""#),
        "{run}"
    );
    assert!(run.contains(r#"if [ "$FULL" != true ]; then arguments+=(--base "$BASE"); fi"#));
    // A pipe would hide a plan that failed.
    assert!(!run.contains(" | "), "{run}");
    assert_eq!(plan["env"]["FULL"], "${{ inputs.full }}");
    let planned = position(&|step| step == plan);
    let uploaded = position(&|step| text(step, "uses") == format!("./{UPLOAD}"));
    assert!(built < planned && planned < uploaded && built.is_some());
    let upload = &all[uploaded.context("the upload")?];
    assert_eq!(upload["with"]["directory"], "${{ runner.temp }}/archives");
    // The builds of a run are one: whoever starts them names the same tests.
    let full = "${{ needs.changes.outputs.full == 'true' }}";
    let ci = jobs(".github/workflows/ci.yml")?;
    for name in ["binaries", "build-and-test"] {
        assert_eq!(ci[name]["with"]["full"], full, "{name}");
    }

    let tests = jobs(TESTS)?;
    assert_eq!(tests["binaries"]["with"]["full"], "${{ inputs.full }}");
    let archives: Vec<_> = tests
        .as_object()
        .context("the jobs")?
        .iter()
        .flat_map(|(job, value)| {
            let steps = value["steps"].as_array().into_iter().flatten();
            steps.map(move |step| (job.as_str(), text(&step["with"], "name")))
        })
        .filter(|(_, artifact)| artifact.starts_with("nextest"))
        .collect();
    assert_eq!(archives, [("test", "nextest-${{ matrix.crate }}")]);
    Ok(())
}

/// The action installs exactly what its lock file names, and no script of a
/// package runs.
#[test]
fn the_archive_upload_installs_locked_packages() -> Result<()> {
    let action: Value = oneyaml::from_str(&read(&format!("{UPLOAD}/action.yml"))?)?;
    let install = running(&action["runs"], "npm")?;
    assert!(text(install, "run").starts_with("npm ci --ignore-scripts"));
    let lock: Value = serde_json::from_str(&read(&format!("{UPLOAD}/package-lock.json"))?)?;
    let package: Value = serde_json::from_str(&read(&format!("{UPLOAD}/package.json"))?)?;
    let locked = &lock["packages"][""]["dependencies"];
    assert_eq!(*locked, package["dependencies"]);
    Ok(())
}

/// A job that prepared what all of them share would repeat it.
#[test]
fn only_one_job_prepares_what_the_test_jobs_share() -> Result<()> {
    let jobs = jobs(TESTS)?;
    for shared in ["mise install java ", "sha256sum"] {
        let with: Vec<_> = jobs
            .as_object()
            .context("the jobs")?
            .iter()
            .filter(|(_, job)| {
                job["steps"]
                    .as_array()
                    .is_some_and(|steps| steps.iter().any(|s| text(s, "run").contains(shared)))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(with, ["prepare"], "{shared}");
    }
    for name in ["test", "gold", "layers", "jobs-invariance", "memory"] {
        assert_eq!(jobs[name]["needs"], "prepare", "{name}");
        running(&jobs[name], "test-environment\"")?;
    }
    Ok(())
}

/// A tool a manifest names without a step to install it would fail the
/// crate's job, and a step that installs one always would slow every job.
#[test]
fn a_crate_job_installs_the_tools_its_manifest_names() -> Result<()> {
    let root = repo_root()?;
    let mut named = BTreeSet::new();
    let mut manifests = vec![root.join("Cargo.toml")];
    for entry in fs::read_dir(root.join("crates"))? {
        manifests.push(entry?.path().join("Cargo.toml"));
    }
    for manifest in manifests.iter().filter(|path| path.is_file()) {
        let table: toml::Table = toml::from_str(&fs::read_to_string(manifest)?)?;
        let tools = table
            .get("package")
            .and_then(|package| package.get("metadata")?.get("vlie")?.get("test-tools"));
        for tool in tools.and_then(toml::Value::as_array).into_iter().flatten() {
            named.insert(tool.as_str().context("a tool's name")?.to_owned());
        }
    }

    let jobs = jobs(TESTS)?;
    let mut installed = BTreeSet::new();
    for step in steps(&jobs["test"])? {
        let tool = text(step, "if")
            .strip_prefix("contains(matrix.tools, '")
            .and_then(|rest| rest.split_once('\''))
            .map(|(tool, _)| tool.to_owned());
        let run = text(step, "run");
        if run.contains("mise install") || run.contains("bazel build") {
            assert!(tool.is_some(), "every crate runs {}", text(step, "name"));
        }
        installed.extend(tool);
    }
    assert_eq!(installed, named);
    Ok(())
}

/// The tests of a pull request run what one build made, in the debug profile.
#[test]
fn a_change_builds_its_tests_once_and_measures_nothing() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let binaries = &ci["binaries"];
    assert_eq!(
        binaries["with"]["tests"],
        "${{ needs.changes.outputs.rust == 'true' }}"
    );
    for input in ["release", "bench"] {
        assert!(binaries["with"][input].is_null(), "{input}");
    }
    assert!(ci["build-and-test"]["with"]["memory"].is_null());

    let tests = jobs(TESTS)?;
    for name in ["prepare", "test", "gold", "layers"] {
        for step in steps(&tests[name])? {
            let run = text(step, "run");
            for command in [
                "cargo build",
                "cargo test",
                "cargo xtask",
                "--release",
                "bench",
            ] {
                assert!(!run.contains(command), "{name} runs {command}");
            }
        }
    }
    Ok(())
}

/// The required check reads the result of the whole test workflow, which is a
/// failure when one of its jobs fails and `cancelled` when one is cut off.
#[test]
fn the_required_check_fails_with_any_test_job() -> Result<()> {
    if which::which("jq").is_err() && std::env::var_os("CI").is_none() {
        return Ok(());
    }
    let ci = jobs(".github/workflows/ci.yml")?;
    assert_eq!(ci["ci"]["if"], "always()");
    let script = text(running(&ci["ci"], "NEEDS_JSON")?, "run");
    let needs = ci["ci"]["needs"].as_array().context("the needed jobs")?;
    let passes = |results: &[(&str, &str)]| -> Result<bool> {
        let mut jobs = serde_json::Map::new();
        for name in needs {
            let name = name.as_str().context("a job's name")?;
            let result = results.iter().find(|(job, _)| *job == name);
            let result = result.map_or("success", |(_, result)| *result);
            jobs.insert(name.to_owned(), json!({ "result": result }));
        }
        let output = Command::new("bash")
            .args(["-e", "-c", script])
            .env("NEEDS_JSON", Value::from(jobs).to_string())
            .envs([("QUICK", "true"), ("RUST", "true"), ("GUIDE", "false")])
            .envs([("GRAMMARS", "false"), ("EDITORS", "")])
            .output()?;
        Ok(output.status.success())
    };
    // GitHub calls a workflow whose unneeded jobs were skipped a success.
    assert!(passes(&[("grammars", "skipped"), ("editors", "skipped")])?);
    for result in ["failure", "cancelled", "skipped"] {
        assert!(!passes(&[("build-and-test", result)])?, "{result}");
    }
    assert!(!passes(&[
        ("binaries", "failure"),
        ("build-and-test", "skipped")
    ])?);
    Ok(())
}
