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

/// The workflows of the repository that `name` calls, directly or through
/// another one.
fn called_workflows(name: &str) -> Result<BTreeSet<String>> {
    let mut called = BTreeSet::new();
    let mut pending = vec![name.to_owned()];
    while let Some(name) = pending.pop() {
        let workflow = jobs(&format!(".github/workflows/{name}.yml"))?;
        for job in workflow.as_object().context("workflow jobs")?.values() {
            let callee = text(job, "uses")
                .strip_prefix("./.github/workflows/")
                .and_then(|file| file.strip_suffix(".yml"));
            if let Some(callee) = callee
                && called.insert(callee.to_owned())
            {
                pending.push(callee.to_owned());
            }
        }
    }
    Ok(called)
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
        run.contains(r#"$RUNNER_TEMP/exact-build/archives/nextest-$crate.tar.zst"#),
        "{run}"
    );
    assert!(run.contains(r#"if [ "$FULL" != true ]; then arguments+=(--base "$BASE"); fi"#));
    // The plan must succeed before its selected archives are staged.
    assert_eq!(plan["shell"], "bash");
    assert!(run.contains(r#" > "$jobs/outputs""#));
    assert!(!run.contains("--archives"));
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

#[test]
fn compiler_cache_is_shared_by_debug_builds_and_warmed_on_main() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let debug = &binaries["debug"];
    assert_eq!(debug["env"]["CARGO_INCREMENTAL"], "0");
    assert_eq!(debug["env"]["SCCACHE_CACHE_SIZE"], "2G");
    assert_eq!(debug["env"]["SCCACHE_CACHE_PROC_MACROS"], "1");
    let all = steps(debug)?;
    let position = |prefix: &str| {
        all.iter()
            .position(|step| text(step, "uses").starts_with(prefix))
    };
    let restore_at = position("actions/cache/restore@").context("compiler restore")?;
    let save_at = position("actions/cache/save@").context("compiler save")?;
    let build_at = all
        .iter()
        .position(|step| text(step, "run").contains("cargo nextest list"))
        .context("test build")?;
    assert!(restore_at < build_at && build_at < save_at);
    assert!(text(&all[build_at], "if").contains("steps.exact-build.outputs.hit != 'true'"));
    assert_eq!(
        all[restore_at]["with"]["path"],
        all[save_at]["with"]["path"]
    );
    assert_eq!(
        all[save_at]["with"]["key"],
        "${{ steps.compiler-cache.outputs.cache-primary-key }}"
    );
    assert!(text(&all[save_at], "if").contains("github.ref == 'refs/heads/main'"));
    assert!(text(running(debug, "--show-stats")?, "run").contains("GITHUB_STEP_SUMMARY"));
    assert!(
        steps(&binaries["release"])?
            .iter()
            .all(|step| !text(step, "uses").contains("cache"))
    );

    let ci = jobs(".github/workflows/ci.yml")?;
    let warm = &ci["warm-compiler-cache"];
    assert!(text(warm, "if").contains("github.event_name == 'push'"));
    assert_eq!(warm["with"]["tests"], true);
    assert_eq!(warm["with"]["cache-only"], true);
    assert!(
        !ci["ci"]["needs"]
            .as_array()
            .context("required jobs")?
            .contains(&Value::from("warm-compiler-cache"))
    );
    let retire = &ci["retire-compiler-caches"];
    assert!(text(retire, "if").contains("github.event_name == 'push'"));
    let cleanup = text(running(retire, "actions/caches/$id")?, "run");
    assert!(cleanup.contains(r#"startswith("debug-sccache-v1-")"#));
    assert!(cleanup.contains(r#"if [ -z "$current" ]; then exit 0; fi"#));
    assert!(cleanup.contains("GITHUB_STEP_SUMMARY"));
    Ok(())
}

#[test]
fn nightly_only_and_release_workflows_have_no_actions_caches() -> Result<()> {
    let mut uncached = called_workflows("nightly")?;
    for shared in called_workflows("ci")? {
        uncached.remove(&shared);
    }
    assert!(uncached.contains("corpus"), "{uncached:?}");
    uncached.extend(
        [
            "release",
            "release-prepare",
            "release-build",
            "release-package",
            "release-publish",
            "release-verify",
        ]
        .map(str::to_owned),
    );
    for name in uncached {
        let workflow = jobs(&format!(".github/workflows/{name}.yml"))?;
        for (job, value) in workflow.as_object().context("workflow jobs")? {
            for step in value["steps"].as_array().into_iter().flatten() {
                let uses = text(step, "uses");
                assert!(
                    !uses.starts_with("actions/cache") && !uses.starts_with("Swatinem/rust-cache"),
                    "{name}/{job}: {uses}"
                );
                if uses.starts_with("jdx/mise-action") {
                    assert_eq!(step["with"]["cache"], false, "{name}/{job}");
                }
                if uses.starts_with("actions/setup-node") {
                    assert_eq!(step["with"]["package-manager-cache"], false, "{name}/{job}");
                }
            }
        }
    }
    for name in ["editor-vscode", "editor-neovim"] {
        let workflow = jobs(&format!(".github/workflows/{name}.yml"))?;
        for step in steps(&workflow["end-to-end"])? {
            let uses = text(step, "uses");
            if uses.starts_with("actions/cache") || uses.starts_with("Swatinem/rust-cache") {
                assert!(
                    text(step, "if").contains("matrix.system == 'Linux'"),
                    "{name}: {uses}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn exact_build_skips_compilation_but_reselects_tests() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let debug = &binaries["debug"];
    let find = text(running(debug, "actions/artifacts?name=")?, "run");
    for input in [
        "HEAD^{tree}",
        "rustc -vV",
        "GITHUB_REF",
        "ImageVersion",
        "RUSTFLAGS",
        "TESTS",
        "head_repository_id",
        "head_sha",
    ] {
        assert!(find.contains(input), "missing exact build input {input}");
    }
    let restore = text(running(debug, "Workspace crate compilations: 0")?, "run");
    assert!(restore.contains("archive-names"));
    assert!(restore.contains("chmod +x"));
    assert!(restore.contains("hit=true"));
    let miss = "steps.exact-build.outputs.hit != 'true'";
    for command in [
        "cargo test --locked --workspace --no-run",
        "cargo nextest list",
        "--archives \"$RUNNER_TEMP/exact-build/archives\"",
    ] {
        assert!(
            text(running(debug, command)?, "if").contains(miss),
            "{command}"
        );
    }
    let stage = running(debug, "test-jobs \"${arguments[@]}\"")?;
    assert_eq!(stage["if"], "inputs.tests && !inputs.cache-only");
    assert!(text(stage, "run").contains("--base"));
    assert!(text(stage, "run").contains("nextest-$crate.tar.zst"));
    let publish = steps(debug)?
        .iter()
        .find(|step| step["name"] == "Publish exact build")
        .context("exact artifact")?;
    assert_eq!(publish["with"]["retention-days"], 1);
    assert_eq!(publish["with"]["path"], "${{ runner.temp }}/exact-build/");
    assert!(text(publish, "if").contains(miss));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn exact_build_restore_preserves_executables_and_rejects_wrong_mode() -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let binaries = jobs(BINARIES)?;
    let restore = text(
        running(&binaries["debug"], "Workspace crate compilations: 0")?,
        "run",
    );
    // The staged binaries-only sibling must not be mistaken for a full
    // workspace test build.
    for (tests, full, expected) in [
        ("false", false, "true"),
        ("true", false, "false"),
        ("true", true, "true"),
    ] {
        let runner = tempfile::tempdir()?;
        let download = runner.path().join("exact-download");
        fs::create_dir_all(download.join("binaries"))?;
        for name in ["vlie", "vlied", "xtask"] {
            let file = download.join("binaries").join(name);
            fs::write(&file, b"binary")?;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        }
        fs::write(download.join("key"), "debug-build-v1-test\n")?;
        if full {
            for name in ["vlie-corpus", "layers", "diagnostics"] {
                fs::write(download.join("binaries").join(name), b"binary")?;
            }
            fs::write(download.join("tests.json"), "{}")?;
            fs::create_dir(download.join("archives"))?;
            fs::write(download.join("archive-names"), "nextest-vlie.tar.zst\n")?;
            fs::write(download.join("archives/nextest-vlie.tar.zst"), b"archive")?;
        }
        let output = runner.path().join("output");
        let summary = runner.path().join("summary");
        assert!(
            Command::new("bash")
                .args(["-eo", "pipefail", "-c", restore])
                .env("RUNNER_TEMP", runner.path())
                .env("GITHUB_OUTPUT", &output)
                .env("GITHUB_STEP_SUMMARY", &summary)
                .env("DOWNLOADED", "success")
                .env("EXACT_NAME", "debug-build-v1-test")
                .env("TESTS", tests)
                .status()?
                .success()
        );
        assert_eq!(
            fs::read_to_string(output)?.trim(),
            format!("hit={expected}")
        );
        let restored = runner.path().join("exact-build/binaries/vlie");
        if expected == "true" {
            assert_ne!(fs::metadata(restored)?.permissions().mode() & 0o111, 0);
            assert!(fs::read_to_string(summary)?.contains("Workspace crate compilations: 0"));
        } else {
            assert!(!restored.exists());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn exact_build_lookup_rejects_artifacts_from_another_event() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let lookup = text(
        running(&binaries["debug"], "actions/artifacts?name=")?,
        "run",
    );
    let dir = tempfile::tempdir()?;
    vlie_test_support::write_executable(
        dir.path().join("gh"),
        r#"#!/bin/bash
case "$*" in
  *actions/artifacts*)
    echo '{"id": 10, "created_at":"2026-12-30T12:00:00Z", "expired":false,"workflow_run":{"id":20,"head_repository_id":42,"head_branch":"main","head_sha":"sha"}}'
    echo '{"id": 11, "created_at":"2026-12-30T11:00:00Z", "expired":false,"workflow_run":{"id":21,"head_repository_id":42,"head_branch":"main","head_sha":"sha"}}'
    ;;
  *actions/runs/20*) echo pull_request ;;
  *actions/runs/21*) echo push ;;
  *) exit 1 ;;
esac
"#,
    )?;
    let output = dir.path().join("output");
    assert!(
        Command::new("bash")
            .args(["-eo", "pipefail", "-c", lookup])
            .current_dir(repo_root()?)
            .env("PATH", crate::support::prepend_path(dir.path())?)
            .env("GITHUB_OUTPUT", &output)
            .env("GITHUB_REPOSITORY", "example/repo")
            .env("GITHUB_RUN_ID", "99")
            .env("GITHUB_SHA", "sha")
            .env("GITHUB_REF", "refs/heads/main")
            .env("GITHUB_EVENT_NAME", "push")
            .env("GITHUB_WORKSPACE", repo_root()?)
            .env("HEAD_REPO", "42")
            .env("HEAD_BRANCH", "main")
            .env("HEAD_SHA", "sha")
            .env("ImageOS", "ubuntu24")
            .env("ImageVersion", "test")
            .env("RUSTFLAGS", "-D warnings")
            .env("CARGO_INCREMENTAL", "0")
            .env("TESTS", "true")
            .status()?
            .success()
    );
    let output = fs::read_to_string(output)?;
    assert!(output.contains("artifact=11\nrun=21\n"), "{output}");
    assert!(!output.contains("artifact=10"));
    Ok(())
}

#[test]
fn pull_request_and_merge_queue_never_run_release_build_or_training() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let ci_obj = ci.as_object().context("ci jobs")?;
    for (name, job) in ci_obj {
        let uses = text(job, "uses");
        assert!(
            !uses.contains("release-")
                && !uses.contains("first-use")
                && !uses.contains("lsp-budgets")
                && !uses.contains("kotlin-probes")
                && !uses.contains("corpus")
                && !uses.contains("oracle"),
            "ci/{name} calls release or benchmark workflow {uses}"
        );
        if uses.ends_with("/binaries.yml") {
            assert!(
                job["with"].get("release").is_none(),
                "ci/{name} must not request release binaries"
            );
        }
        if uses.ends_with("/build-and-test.yml") {
            assert!(
                job["with"].get("memory").is_none() || job["with"]["memory"] == false,
                "ci/{name} must not request release memory budgets"
            );
        }
        if uses.ends_with("/editors.yml") {
            let systems = job["with"].get("systems");
            assert!(
                systems.is_none() || systems == Some(&Value::from("Linux")),
                "ci/{name} must only run Linux debug editor jobs"
            );
            let editors_doc: Value = oneyaml::from_str(&fs::read_to_string(
                repo_root()?.join(".github/workflows/editors.yml"),
            )?)?;
            assert_eq!(
                editors_doc["on"]["workflow_call"]["inputs"]["systems"]["default"],
                "Linux",
                "editors.yml default systems must stay Linux"
            );
        }
    }
    for name in called_workflows("ci")? {
        let workflow_text = fs::read_to_string(repo_root()?.join(format!(".github/workflows/{name}.yml")))?;
        assert!(
            !workflow_text.contains("--profile dist")
                && !workflow_text.contains("pgo.sh")
                && !workflow_text.contains("pgo-train"),
            "{name} must not run dist builds or PGO training"
        );
    }
    Ok(())
}
