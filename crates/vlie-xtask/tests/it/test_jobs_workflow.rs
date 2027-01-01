// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks how the CI workflows run the jobs `cargo xtask test-jobs` lists.

use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use crate::support::repo_root;
use vlie_test_support::write_executable;

const TESTS: &str = ".github/workflows/build-and-test.yml";
const COVERAGE: &str = ".github/workflows/coverage.yml";
const ENVIRONMENT: &str = ".github/workflows/test-environment.yml";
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

/// The first step of `job` that uses an action whose name starts with `action`.
fn using<'a>(job: &'a Value, action: &str) -> Result<&'a Value> {
    steps(job)?
        .iter()
        .find(|step| text(step, "uses").starts_with(action))
        .with_context(|| format!("no step uses {action}"))
}

#[test]
fn the_jobs_are_those_of_the_plan() -> Result<()> {
    let jobs = jobs(TESTS)?;
    let plan = text(running(&jobs["prepare"], "test-jobs/outputs")?, "run");
    assert!(plan.contains(r#"/outputs" >> "$GITHUB_OUTPUT""#), "{plan}");

    let test = &jobs["test"];
    assert_eq!(test["name"], "${{ matrix.name }}");
    assert_eq!(
        test["strategy"]["matrix"]["include"],
        "${{ fromJSON(needs.prepare.outputs.crates) }}"
    );
    // The archives hold the tests of the crates, and a job runs all of them or
    // the part that the list gives it.
    let run = running(test, "ci:test-crates")?;
    assert_eq!(run["run"], "mise run ci:test-crates");
    for (name, value) in [
        ("CRATES", "${{ matrix.crates }}"),
        ("FILTER", "${{ matrix.filter }}"),
        ("PARTITION", "${{ matrix.partition }}"),
    ] {
        assert_eq!(run["env"][name], value);
    }

    let gold = &jobs["gold"];
    assert_eq!(gold["name"], "Gold fixtures ${{ matrix.share }}");
    assert_eq!(
        gold["strategy"]["matrix"]["share"],
        "${{ fromJSON(needs.prepare.outputs.gold) }}"
    );
    let run = text(running(gold, "/diagnostics\"\n")?, "run");
    assert!(run.contains("/test-jobs/gold/$SHARE.txt"), "{run}");
    let run = text(running(&jobs["layers"], "/layers\"\n")?, "run");
    assert!(!run.contains("VLIE_GOLD_ONLY"), "{run}");

    for (name, empty) in [("test", "crates"), ("gold", "gold")] {
        assert_eq!(jobs[name]["strategy"]["fail-fast"], false, "{name}");
        let condition = text(&jobs[name], "if");
        // A matrix of no job is an error.
        let guard = format!("needs.prepare.outputs.{empty} != '[]'");
        assert!(condition.contains(&guard), "{name}: {condition}");
        assert_eq!(jobs[name]["timeout-minutes"], 60, "{name}");
    }
    Ok(())
}

/// The archives stay with the run that built them, which can be an earlier one.
#[test]
fn a_test_job_downloads_the_archives_of_its_crates() -> Result<()> {
    let build = &jobs(BINARIES)?["debug"];
    let make = running(build, "ci:exact-build make")?;
    assert!(text(make, "run").contains(r#"--archives "$RUNNER_TEMP/archives""#));
    let upload = using(build, &format!("./{UPLOAD}"))?;
    assert_eq!(upload["with"]["directory"], "${{ runner.temp }}/archives");
    // The builds of a run are one: whoever starts them names the same tests.
    let full = "${{ needs.changes.outputs.full == 'true' }}";
    let ci = jobs(".github/workflows/ci.yml")?;
    for name in ["binaries", "build-and-test"] {
        assert_eq!(ci[name]["with"]["full"], full, "{name}");
    }

    let tests = jobs(TESTS)?;
    assert_eq!(tests["binaries"]["with"]["full"], "${{ inputs.full }}");
    let download = using(&tests["test"], "actions/download-artifact@")?;
    let with = &download["with"];
    assert_eq!(with["run-id"], "${{ needs.prepare.outputs.archives-run }}");
    assert_eq!(with["github-token"], "${{ github.token }}");
    assert_eq!(with["merge-multiple"], true);

    let pattern = running(&tests["test"], "pattern=nextest-")?;
    let directory = tempfile::tempdir()?;
    for (crates, expected) in [
        ("vlie", "pattern=nextest-vlie\n"),
        ("vlie-cfg vlie-ipc", "pattern=nextest-{vlie-cfg,vlie-ipc}\n"),
    ] {
        let output = directory.path().join(crates);
        let status = Command::new("bash")
            .args(["-eo", "pipefail", "-c", text(pattern, "run")])
            .env("CRATES", crates)
            .env("GITHUB_OUTPUT", &output)
            .status()?;
        assert!(status.success());
        assert_eq!(fs::read_to_string(output)?, expected);
    }
    Ok(())
}

/// The action installs exactly what its lock file names, and no script of a
/// package runs.
#[test]
fn the_archive_upload_installs_locked_packages() -> Result<()> {
    let action: Value = oneyaml::from_str(&read(&format!("{UPLOAD}/action.yml"))?)?;
    let install = running(&action["runs"], "npm")?;
    assert!(text(install, "run").contains(" npm ci --ignore-scripts"));
    let lock: Value = serde_json::from_str(&read(&format!("{UPLOAD}/package-lock.json"))?)?;
    let package: Value = serde_json::from_str(&read(&format!("{UPLOAD}/package.json"))?)?;
    let locked = &lock["packages"][""]["dependencies"];
    assert_eq!(*locked, package["dependencies"]);
    Ok(())
}

/// A job that prepared what several of them share would repeat it, and a job
/// that restored what its tests don't read would wait for nothing.
#[test]
fn a_job_restores_only_the_layers_its_tests_read() -> Result<()> {
    let jobs = jobs(TESTS)?;
    const SETUP: &str = "./.github/actions/setup-test-environment";
    for (name, layers) in [
        (
            "test",
            json!({
                "runner": true,
                "jdk": "${{ contains(matrix.tools, 'jdk') }}",
                "gold": "${{ contains(matrix.tools, 'gold') }}",
            }),
        ),
        ("gold", json!({"jdk": true, "gold": true})),
        // A fixture of this tree can name a javac release too.
        ("layers", json!({"jdk": true, "gold": true})),
        ("jobs-invariance", json!({"jdk": true})),
    ] {
        assert_eq!(jobs[name]["needs"], "prepare", "{name}");
        assert_eq!(using(&jobs[name], SETUP)?["with"], layers, "{name}");
        let prepares = steps(&jobs[name])?
            .iter()
            .any(|step| text(step, "run").contains("ci:prepare-env"));
        assert!(!prepares, "{name}");
    }
    Ok(())
}

/// A layer that no run has saved is filled by one job, and whoever restores it
/// needs that job, directly or through the workflow that calls its own.
#[test]
fn every_layer_is_filled_before_a_job_restores_it() -> Result<()> {
    const FILL: &str = "./.github/workflows/test-environment.yml";
    let needs = |job: &Value, name: &str| match &job["needs"] {
        Value::Array(needed) => needed.iter().any(|needed| needed == name),
        needed => needed == name,
    };
    // The callers of a run fill the layers once for all they call.
    for pipeline in ["ci", "nightly"] {
        let jobs = jobs(&format!(".github/workflows/{pipeline}.yml"))?;
        assert_eq!(jobs["test-environment"]["uses"], FILL, "{pipeline}");
        for name in ["build-and-test", "coverage"] {
            assert!(needs(&jobs[name], "test-environment"), "{pipeline} {name}");
            assert!(jobs[name]["with"]["standalone"].is_null(), "{name}");
        }
    }
    // A run of one of them alone fills them itself.
    for (path, before) in [(TESTS, "prepare"), (COVERAGE, "measure")] {
        let jobs = jobs(path)?;
        let fill = &jobs["test-environment"];
        assert_eq!(fill["uses"], FILL, "{path}");
        let condition = text(fill, "if");
        assert!(condition.starts_with("inputs.standalone"), "{condition}");
        assert!(needs(&jobs[before], "test-environment"), "{path}");
        // A skipped job would skip all that need it.
        assert!(text(&jobs[before], "if").contains("!failure()"), "{path}");
        for (name, job) in jobs.as_object().context("workflow jobs")? {
            for step in job["steps"].as_array().into_iter().flatten() {
                let fills = text(step, "run").contains("ci:prepare-env --layer");
                assert!(!fills, "{path} {name}");
            }
        }
    }
    let prepare = jobs(".github/workflows/release-prepare.yml")?;
    assert_eq!(prepare["coverage"]["with"]["standalone"], true);
    let measure = &jobs(COVERAGE)?["measure"];
    let layers = &using(measure, "./.github/actions/setup-test-environment")?["with"];
    let gold = "${{ contains(matrix.tools, 'gold') }}";
    assert_eq!(*layers, json!({"jdk": true, "gold": gold}));
    Ok(())
}

/// The action that restores a layer names the key that it was saved
/// under, or no job would find it.
#[test]
fn a_layer_is_restored_under_the_key_it_was_saved_with() -> Result<()> {
    let action: Value =
        oneyaml::from_str(&read(".github/actions/setup-test-environment/action.yml")?)?;
    let keys = |job: &Value| -> Result<Vec<(String, String)>> {
        Ok(steps(job)?
            .iter()
            .filter(|step| text(step, "uses").starts_with("actions/cache/restore@"))
            .map(|step| {
                let part = |key| text(&step["with"], key).to_owned();
                (part("path"), part("key"))
            })
            .collect())
    };
    let restored = keys(&action["runs"])?;
    assert_eq!(restored.len(), 3);
    assert_eq!(restored, keys(&jobs(ENVIRONMENT)?["fill"])?);
    for step in steps(&action["runs"])? {
        if text(step, "uses").starts_with("actions/cache/restore@") {
            assert_eq!(step["with"]["fail-on-cache-miss"], true);
        }
    }
    Ok(())
}

/// Every condition of a step names a tool that some manifest names, or the step
/// never runs. `vlie-xtask` turns the other tools into the names to install.
#[test]
fn a_step_for_a_tool_names_one_of_a_manifest() -> Result<()> {
    let root = repo_root()?;
    let mut named = BTreeSet::new();
    let mut manifests = vec![root.join("Cargo.toml")];
    for entry in fs::read_dir(root.join("crates"))? {
        manifests.push(entry?.path().join("Cargo.toml"));
    }
    for manifest in manifests.iter().filter(|path| path.is_file()) {
        let table: toml::Table = toml::from_str(&fs::read_to_string(manifest)?)?;
        let needs = table
            .get("package")
            .and_then(|package| package.get("metadata")?.get("vlie"));
        let group = needs.and_then(|needs| needs.get("test-group"));
        for table in needs.into_iter().chain(group) {
            let tools = table.get("test-tools").and_then(toml::Value::as_array);
            for tool in tools.into_iter().flatten() {
                named.insert(tool.as_str().context("a tool's name")?.to_owned());
            }
        }
    }

    let jobs = jobs(TESTS)?;
    // These are layers of the test environment.
    let mut used = BTreeSet::from(["gold", "jdk"].map(str::to_owned));
    for step in steps(&jobs["test"])? {
        let tool = text(step, "if")
            .strip_prefix("contains(matrix.tools, '")
            .and_then(|rest| rest.split_once('\''))
            .map(|(tool, _)| tool.to_owned());
        used.extend(tool);
    }
    assert_eq!(used, named);
    let install = using(&jobs["test"], "./.github/actions/setup-mise")?;
    assert_eq!(install["with"]["tools"], "${{ matrix.mise }}");
    Ok(())
}

/// The tests of a pull request run what one build made, in the debug profile.
#[test]
fn a_change_builds_its_tests_once_and_measures_nothing() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let binaries = &ci["binaries"];
    assert_eq!(
        binaries["with"]["tests"],
        "${{ needs.changes.outputs.tests == 'true' }}"
    );
    for input in ["release", "tools"] {
        assert!(binaries["with"][input].is_null(), "{input}");
    }
    assert!(!called_workflows("ci")?.contains("memory"));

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

/// The required check reads the result of every workflow. A selected one that was
/// skipped, as after a failed build, fails it like a failure does.
#[test]
fn the_required_check_fails_with_any_selected_job() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let gate = &ci["ci"];
    assert!(text(gate, "if").contains("always()"));
    let verify = running(gate, "ci:verify-gate")?;
    assert_eq!(verify["env"]["NEEDS_JSON"], "${{ toJSON(needs) }}");
    assert_eq!(
        verify["env"]["EXPECTED"],
        "${{ needs.changes.outputs.expected }}"
    );

    let needs: Vec<_> = gate["needs"]
        .as_array()
        .context("the needed jobs")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let passes = |results: &[(&str, &str)]| -> Result<bool> {
        let mut jobs = serde_json::Map::new();
        for name in &needs {
            let result = results.iter().find(|(job, _)| job == name);
            let result = result.map_or("success", |(_, result)| *result);
            jobs.insert(
                (*name).to_owned(),
                json!({ "result": result, "outputs": {} }),
            );
        }
        let output = Command::new(crate::xtask())
            .args(["ci", "verify-gate"])
            .env("NEEDS_JSON", Value::from(jobs).to_string())
            .env(
                "EXPECTED",
                "changes policies code-checks binaries build-and-test",
            )
            .output()?;
        Ok(output.status.success())
    };
    // GitHub calls a workflow whose unneeded jobs were skipped a success.
    assert!(passes(&[("grammars", "skipped"), ("editors", "skipped")])?);
    for job in ["build-and-test", "binaries"] {
        for result in ["failure", "cancelled", "skipped"] {
            assert!(!passes(&[(job, result)])?, "{job} {result}");
        }
    }
    assert!(!passes(&[("grammars", "failure")])?);
    Ok(())
}

/// Dependabot edits the text of a request right after it pushes. The run of that
/// edit has another name and group, so it neither reports the required check nor
/// stops the run of the commit.
#[test]
fn a_text_edit_of_dependabot_checks_nothing() -> Result<()> {
    let workflow: Value = oneyaml::from_str(&read(".github/workflows/ci.yml")?)?;
    let edit = "github.event.action == 'edited' && github.actor == 'dependabot[bot]' \
                && !github.event.changes.base";
    assert_eq!(
        workflow["run-name"],
        format!("${{{{ {edit} && 'CI (text edit)' || '' }}}}")
    );
    let group = text(&workflow["concurrency"], "group");
    assert!(
        group.contains(&format!("{edit} && github.run_id")),
        "{group}"
    );
    let gate = &workflow["jobs"]["ci"];
    assert_eq!(
        gate["name"],
        format!("${{{{ {edit} && 'CI (text edit)' || 'CI' }}}}")
    );
    for name in ["changes", "ci"] {
        let condition = text(&workflow["jobs"][name], "if");
        assert!(
            condition.contains(&format!("!({edit})")),
            "{name}: {condition}"
        );
    }
    // Every other job needs an output or the success of `changes`.
    for (name, job) in workflow["jobs"].as_object().context("the jobs")? {
        if !matches!(name.as_str(), "changes" | "ci" | "retire-caches") {
            assert!(text(job, "if").contains("needs.changes."), "{name}");
        }
    }
    Ok(())
}

/// The check of an update must not come from the update, or from a cache that its
/// own run may have filled.
#[test]
fn the_check_of_a_dependency_update_is_built_from_the_base() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let gate = &ci["ci"];
    let base = steps(gate)?
        .iter()
        .find(|step| step["with"]["path"] == "base")
        .context("the checkout of the base")?;
    assert_eq!(base["with"]["ref"], "${{ needs.changes.outputs.pr-base }}");
    assert_eq!(base["with"]["persist-credentials"], false);
    let build = running(gate, "cargo build --locked -p vlie-xtask")?;
    assert!(build["env"].is_null(), "the build gets no token");
    let check = running(gate, "check-contribution")?;
    assert_eq!(check["run"], "./target/debug/xtask check-contribution");
    for step in [build, check] {
        assert_eq!(step["working-directory"], "base");
        assert!(text(step, "if").contains("'dependabot[bot]'"));
    }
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
    let position = |found: &Value| all.iter().position(|step| step == found);
    let restore = using(debug, "actions/cache/restore@")?;
    let save = using(debug, "actions/cache/save@")?;
    let make = running(debug, "ci:exact-build make")?;
    let warm = running(debug, "cargo test --locked --workspace --no-run")?;
    for build in [make, warm] {
        assert!(position(restore) < position(build) && position(build) < position(save));
    }
    assert_eq!(restore["with"]["path"], save["with"]["path"]);
    assert_eq!(
        save["with"]["key"],
        "${{ steps.compiler-cache.outputs.cache-primary-key }}"
    );
    assert!(text(save, "if").contains("github.ref == 'refs/heads/main'"));
    assert!(text(running(debug, "--show-stats")?, "run").contains("GITHUB_STEP_SUMMARY"));
    assert!(
        steps(&binaries["release"])?
            .iter()
            .all(|step| !text(step, "uses").contains("cache"))
    );

    let ci = jobs(".github/workflows/ci.yml")?;
    let warm = &ci["warm-compiler-cache"];
    // A push without a change of Rust has nothing to compile.
    assert_eq!(
        warm["if"],
        "github.event_name == 'push' && needs.changes.outputs.warm == 'true'"
    );
    assert_eq!(warm["with"]["tests"], true);
    assert_eq!(warm["with"]["cache-only"], true);
    assert!(
        !ci["ci"]["needs"]
            .as_array()
            .context("required jobs")?
            .contains(&Value::from("warm-compiler-cache"))
    );
    Ok(())
}

/// Whether a job of the workflow `name`, or of one it calls, saves a cache.
/// The setup actions, which every run shares, don't count.
fn saves_a_cache(name: &str) -> Result<bool> {
    let mut workflows = called_workflows(name)?;
    workflows.insert(name.to_owned());
    for workflow in workflows {
        let text = read(&format!(".github/workflows/{workflow}.yml"))?;
        if text.contains("actions/cache/save@") || text.contains("Swatinem/rust-cache@") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A cache that is saved after the old ones are retired leaves both behind.
#[test]
fn old_caches_are_retired_after_every_job_that_saves_one() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let retire = &ci["retire-caches"];
    let needs = retire["needs"].as_array().context("needs")?;
    let mut writers = Vec::new();
    for (name, job) in ci.as_object().context("the jobs")? {
        let called = text(job, "uses")
            .strip_prefix("./.github/workflows/")
            .and_then(|file| file.strip_suffix(".yml"));
        if let Some(called) = called
            && saves_a_cache(called)?
        {
            writers.push(name.as_str());
        }
    }
    assert!(writers.contains(&"coverage"), "{writers:?}");
    for writer in writers {
        assert!(needs.contains(&Value::from(writer)), "{writer}");
    }
    let required = ci["ci"]["needs"].as_array().context("required jobs")?;
    assert!(!required.contains(&Value::from("retire-caches")));
    assert_eq!(
        retire["if"],
        "${{ !cancelled() && github.event_name == 'push' }}"
    );
    // Pushes that arrive while it waits don't stop it.
    let checkout = using(retire, "actions/checkout@")?;
    assert_eq!(checkout["with"]["ref"], "main");
    let run = running(retire, "ci:retire-caches")?;
    assert!(text(run, "run").contains("--commit \"$(git rev-parse HEAD)\""));
    Ok(())
}

/// A pull request restores the instrumented objects that a push to `main`
/// built, as the unit jobs build them.
#[test]
fn a_push_to_main_fills_the_compiler_cache_of_the_unit_jobs() -> Result<()> {
    let coverage = jobs(COVERAGE)?;
    let (cache, measure) = (&coverage["cache"], &coverage["measure"]);
    assert_eq!(cache["if"], "inputs.fill-cache");
    assert!(cache["needs"].is_null(), "it waits for no job");
    assert_eq!(cache["env"], measure["env"]);
    let restore = using(cache, "actions/cache/restore@")?;
    let save = using(cache, "actions/cache/save@")?;
    let build = running(cache, "ci:coverage build")?;
    let all = steps(cache)?;
    let position = |found: &Value| all.iter().position(|step| step == found);
    assert!(position(restore) < position(build) && position(build) < position(save));
    // The key that a unit job restores, whose matrix names its kind.
    let measured = text(
        &using(measure, "actions/cache/restore@")?["with"],
        "restore-keys",
    );
    assert_eq!(
        text(&restore["with"], "restore-keys"),
        measured.replace("${{ matrix.kind }}", "unit")
    );
    assert!(text(save, "if").contains("github.ref == 'refs/heads/main'"));
    // The hits of a run are read from its log, and a failed count fails.
    for job in [cache, measure] {
        let statistics = running(job, "--show-stats")?;
        assert_eq!(statistics["shell"], "bash");
        assert!(text(statistics, "run").contains("| tee -a \"$GITHUB_STEP_SUMMARY\""));
    }

    let ci = jobs(".github/workflows/ci.yml")?;
    assert_eq!(
        ci["changes"]["outputs"]["coverage-cache"],
        "${{ steps.select.outputs.coverage-cache }}"
    );
    assert_eq!(
        ci["coverage"]["with"]["fill-cache"],
        "${{ needs.changes.outputs.coverage-cache == 'true' }}"
    );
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
            "release-acceptance",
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
                // The corpora of the nights before are the state of the fuzzing.
                let corpus = name == "fuzz" && text(step, "name").ends_with(" the corpus");
                let caches = uses.starts_with("actions/cache")
                    || uses.starts_with("Swatinem/rust-cache")
                    // What a release publishes comes from its own run alone.
                    || name.starts_with("release") && uses == "./.github/actions/setup-xtask";
                assert!(corpus || !caches, "{name}/{job}: {uses}");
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

/// A run that finds the build of its commit installs no compiler and uploads no
/// archive again. The mark comes after them, so it proves that they are there.
#[test]
fn an_exact_build_compiles_nothing_and_is_marked_last() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let debug = &binaries["debug"];
    let miss = "steps.restored.outputs.hit != 'true'";
    for command in [
        "rustup toolchain install",
        "mise which sccache",
        "cargo fetch",
        "ci:exact-build make",
    ] {
        assert!(
            text(running(debug, command)?, "if").contains(miss),
            "{command}"
        );
    }
    let upload = using(debug, &format!("./{UPLOAD}"))?;
    assert!(text(upload, "if").contains(miss));

    let find = running(debug, "ci:exact-build find")?;
    for variable in ["GH_TOKEN", "HEAD_REPO", "HEAD_BRANCH", "HEAD_SHA"] {
        assert!(find["env"][variable].is_string(), "{variable}");
    }
    let all = steps(debug)?;
    let named = |name: &str| all.iter().position(|step| step["with"]["name"] == name);
    let marked = named("${{ steps.exact.outputs.name }}").context("the mark")?;
    let archives = all.iter().position(|step| step == upload);
    let binaries = named("debug-binaries").context("the upload of the binaries")?;
    assert!(archives < Some(marked) && binaries < marked);
    let mark = &all[marked];
    assert_eq!(
        mark["with"]["path"],
        "${{ runner.temp }}/binaries/build.json"
    );
    assert_eq!(mark["with"]["retention-days"], 1);
    assert!(text(mark, "if").contains(miss));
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
                && !uses.contains("oracle")
                && !uses.contains("memory"),
            "ci/{name} calls release or benchmark workflow {uses}"
        );
        if uses.ends_with("/binaries.yml") {
            assert!(
                job["with"].get("release").is_none(),
                "ci/{name} must not request release binaries"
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
                editors_doc["on"]["workflow_call"]["inputs"]["systems"]["default"], "Linux",
                "editors.yml default systems must stay Linux"
            );
        }
    }
    for name in called_workflows("ci")? {
        let workflow_text =
            fs::read_to_string(repo_root()?.join(format!(".github/workflows/{name}.yml")))?;
        assert!(
            !workflow_text.contains("--profile dist")
                && !workflow_text.contains("pgo:")
                && !workflow_text.contains("pgo-train"),
            "{name} must not run dist builds or PGO training"
        );
    }
    Ok(())
}

/// The report says which examples failed, so a run that fails has to keep it.
#[test]
fn a_failed_oracle_run_keeps_its_report() -> Result<()> {
    let jobs = jobs(".github/workflows/oracle.yml")?;
    let script = text(running(&jobs["oracle"], "--javac-examples")?, "run");
    for suite in ["javac", "kotlin"] {
        let dir = tempfile::tempdir()?;
        let oracle = dir.path().join("vlie-oracle");
        // Writes its report where `--out` says, or where the examples go
        // without it, and fails as a run with a difference does.
        write_executable(
            &oracle,
            r#"#!/bin/sh
out=target/oracle/examples/report.json
while [ $# -gt 0 ]; do
  if [ "$1" = --out ]; then out=$2; fi
  shift
done
mkdir -p "$(dirname "$out")"
echo '{}' > "$out"
exit 1
"#,
        )?;
        let status = Command::new("bash")
            .args(["--noprofile", "--norc", "-e", "-c", script])
            .current_dir(dir.path())
            .env("VLIE_ORACLE", &oracle)
            .env("SUITE", suite)
            .env("SHARD", "1/1")
            .env("TAG", "tag")
            .env("SUBPATH", "")
            .status()?;
        assert!(!status.success(), "{suite} hides the failure");
        assert!(dir.path().join("oracle-out/oracle-tag.log").is_file());
        assert!(
            dir.path().join("oracle-out/report-tag.json").is_file(),
            "{suite}"
        );
    }
    Ok(())
}
