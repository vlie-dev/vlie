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
const DETERMINISM: &str = ".github/workflows/parallel-determinism.yml";
const CACHE: &str = ".github/workflows/compiler-cache.yml";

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
    let coverage = jobs(COVERAGE)?;
    let plan = &coverage["plan"];
    assert!(text(running(plan, "ci:coverage plan --mode")?, "run").contains("--mode"));
    let measure = &coverage["measure"];
    assert_eq!(measure["name"], "${{ matrix.name }}");
    assert_eq!(
        measure["strategy"]["matrix"]["include"],
        "${{ fromJSON(needs.plan.outputs.jobs) }}"
    );
    assert_eq!(measure["strategy"]["fail-fast"], false);
    assert!(text(measure, "if").contains("needs.plan.outputs.jobs != '[]'"));
    let run = running(measure, "ci:coverage measure")?;
    assert!(text(run, "run").contains("--verdict"));
    assert_eq!(run["env"]["COVERAGE_JOB"], "${{ matrix.name }}");
    assert_eq!(run["continue-on-error"], true);
    assert!(text(running(measure, "test-verdict\")\" = passed")?, "if").contains("always()"));
    let tests = jobs(TESTS)?;
    assert_eq!(tests["instrumented"]["with"]["measure-only"], true);
    let ci = jobs(".github/workflows/ci.yml")?;
    assert_eq!(
        ci["coverage"]["with"]["collect-only"],
        "${{ needs.changes.outputs.tests == 'true' }}"
    );
    Ok(())
}

/// Each subject builds its own tests using the plan and the compiler cache.
#[test]
fn a_test_job_builds_its_own_crates() -> Result<()> {
    let coverage = jobs(COVERAGE)?;
    assert!(coverage.get("build").is_none());
    let measure = &coverage["measure"];
    assert!(
        measure["needs"]
            .as_array()
            .context("coverage dependencies")?
            .iter()
            .all(|job| job == "plan" || job == "test-environment")
    );
    let run = text(running(measure, "ci:coverage measure")?, "run");
    assert!(run.contains("--plan") && !run.contains("--archive"));
    assert!(
        steps(measure)?
            .iter()
            .all(|step| step["with"]["name"] != "${{ matrix.archive }}")
    );
    let normal = jobs(BINARIES)?;
    assert!(!text(running(&normal["debug"], "ci:exact-build make")?, "run").contains("--archives"));
    Ok(())
}

/// A job that prepared what several of them share would repeat it, and a job
/// that restored what its tests don't read would wait for nothing.
#[test]
fn a_job_restores_only_the_layers_its_tests_read() -> Result<()> {
    const SETUP: &str = "./.github/actions/setup-test-environment";
    let coverage = jobs(COVERAGE)?;
    let measure = &coverage["measure"];
    assert_eq!(
        using(measure, SETUP)?["with"],
        json!({
            "runner": true,
            "jdk": "${{ contains(matrix.tools, 'jdk') }}",
            "gold": "${{ contains(matrix.tools, 'gold') }}",
        })
    );
    let determinism = jobs(DETERMINISM)?;
    assert_eq!(
        using(&determinism["check"], SETUP)?["with"],
        json!({"jdk": true})
    );
    assert!(running(measure, "ci:prepare-env").is_err());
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
    for pipeline in ["ci", "nightly"] {
        let workflow = jobs(&format!(".github/workflows/{pipeline}.yml"))?;
        assert_eq!(workflow["test-environment"]["uses"], FILL, "{pipeline}");
        assert!(needs(&workflow["build-and-test"], "test-environment"));
        assert!(!needs(&workflow["build-and-test"], "binaries"));
        assert!(!needs(&workflow["build-and-test"], "debug-binaries"));
        assert!(needs(&workflow["determinism"], "test-environment"));
        let debug_build = if pipeline == "ci" {
            "binaries"
        } else {
            "debug-binaries"
        };
        assert!(needs(&workflow["determinism"], debug_build));
        assert!(needs(&workflow["server-editors"], debug_build));
        assert!(!needs(&workflow["editors"], debug_build));
        assert!(needs(&workflow["coverage"], "build-and-test"));
    }
    let editors: Value = oneyaml::from_str(&read(".github/workflows/editors.yml")?)?;
    assert!(text(&editors["concurrency"], "group").contains("github.run_id, inputs.editors"));
    for (path, before) in [(TESTS, "instrumented"), (COVERAGE, "measure")] {
        let workflow = jobs(path)?;
        assert_eq!(workflow["test-environment"]["uses"], FILL);
        assert!(text(&workflow["test-environment"], "if").starts_with("inputs.standalone"));
        assert!(needs(&workflow[before], "test-environment"));
        assert!(text(&workflow[before], "if").contains("!failure()"));
    }
    let prepare = jobs(".github/workflows/release-prepare.yml")?;
    assert_eq!(prepare["coverage"]["with"]["standalone"], true);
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
    Ok(())
}

/// A metadata hit does not guarantee that the archive can be restored. Each
/// requested layer that could not be restored is prepared in the test job
/// with the same pinned tools as the cache producer.
#[test]
fn a_missing_test_layer_is_prepared_from_pins_before_activation() -> Result<()> {
    const PREPARE: &str = "./.github/actions/prepare-test-layer";
    let setup: Value =
        oneyaml::from_str(&read(".github/actions/setup-test-environment/action.yml")?)?;
    let producer = jobs(ENVIRONMENT)?;
    let consumer_steps = steps(&setup["runs"])?;
    let producer_steps = steps(&producer["fill"])?;
    let prepare: Value =
        oneyaml::from_str(&read(".github/actions/prepare-test-layer/action.yml")?)?;
    let tool_steps = steps(&prepare["runs"])?;
    for (layer, tools, directory) in [
        ("runner", "github:nextest-rs/nextest", None),
        ("jdk", "java", None),
        ("gold", "java", Some("tests/toolchains/gold")),
    ] {
        let requested = format!("inputs.{layer} == 'true'");
        let missed = format!("steps.{layer}.outputs.cache-hit != 'true'");
        let restore_index = consumer_steps
            .iter()
            .position(|step| step["id"] == layer)
            .context("restore step")?;
        let restore = &consumer_steps[restore_index];
        assert!(text(restore, "uses").starts_with("actions/cache/restore@"));
        assert_eq!(restore["if"], requested);
        assert_eq!(restore["with"]["fail-on-cache-miss"], false);
        let fallback = &consumer_steps[restore_index + 1];
        assert_eq!(fallback["uses"], PREPARE);
        assert_eq!(fallback["if"], format!("{requested} && {missed}"));
        assert_eq!(fallback["with"]["layer"], layer);

        let lookup_index = producer_steps
            .iter()
            .position(|step| step["id"] == layer)
            .context("lookup step")?;
        let fill = &producer_steps[lookup_index + 1];
        assert_eq!(fill["uses"], PREPARE);
        assert_eq!(fill["if"], missed);
        assert_eq!(fill["with"], fallback["with"]);
        let save = &producer_steps[lookup_index + 2];
        assert!(text(save, "uses").starts_with("actions/cache/save@"));
        assert_eq!(save["if"], missed);

        let install = tool_steps
            .iter()
            .find(|step| step["if"] == format!("inputs.layer == '{layer}'"))
            .context("pinned tool installation")?;
        assert_eq!(install["uses"], "./.github/actions/setup-mise");
        assert_eq!(install["with"]["tools"], tools);
        assert_eq!(install["with"]["directory"].as_str(), directory);
    }
    assert!(text(consumer_steps.last().context("activation")?, "run").contains("--activate"));
    assert!(
        !consumer_steps
            .iter()
            .any(|step| text(step, "uses").starts_with("actions/cache/save@"))
    );
    let fill = tool_steps.last().context("prepare step")?;
    assert_eq!(fill["env"]["LAYER"], "${{ inputs.layer }}");
    assert_eq!(
        fill["run"],
        "mise run ci:prepare-env --layer \"$LAYER\" --directory \"$RUNNER_TEMP/test-environment\""
    );
    Ok(())
}

/// Every condition of a step names a tool that some manifest names, or the step
/// never runs. `vlie-xtask` turns the other tools into the names to install.
#[test]
fn a_step_for_a_tool_names_one_of_a_manifest() -> Result<()> {
    let root = repo_root()?;
    let graph = vlie_xtask_verify::verify::graph::WorkspaceGraph::load(&root)?;
    let named: BTreeSet<String> = graph
        .test_tools
        .values()
        .flatten()
        .map(|tool| {
            let value = serde_json::to_value(tool)?;
            Ok(value.as_str().context("a tool's name")?.to_owned())
        })
        .collect::<Result<_>>()?;
    let coverage = jobs(COVERAGE)?;
    let mut used = BTreeSet::from(["gold", "jdk"].map(str::to_owned));
    for step in steps(&coverage["measure"])? {
        let tool = text(step, "if")
            .strip_prefix("contains(matrix.tools, '")
            .and_then(|rest| rest.split_once('\''))
            .map(|(tool, _)| tool.to_owned());
        used.extend(tool);
    }
    // Kotlin and other tools with a mise pin are also installed by matrix.mise.
    assert!(used.is_subset(&named));
    let install = using(&coverage["measure"], "./.github/actions/setup-mise")?;
    assert!(text(&install["with"], "tools").contains("${{ matrix.mise }}"));
    Ok(())
}

/// Pull request subjects compile and run their own tests; the report reuses their parts.
#[test]
fn a_change_builds_its_tests_once_for_verdict_and_coverage() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    assert_eq!(
        ci["binaries"]["with"]["tests"],
        "${{ needs.changes.outputs.determinism == 'true' }}"
    );
    let tests = jobs(TESTS)?;
    assert_eq!(
        tests["instrumented"]["uses"],
        "./.github/workflows/coverage.yml"
    );
    assert_eq!(tests["instrumented"]["with"]["measure-only"], true);
    assert_eq!(tests["binaries"]["if"], "inputs.standalone && inputs.full");
    assert!(text(&tests["jobs-invariance"], "if").contains("inputs.standalone && inputs.full"));
    for pipeline in ["ci", "nightly"] {
        let jobs = jobs(&format!(".github/workflows/{pipeline}.yml"))?;
        assert_eq!(
            jobs["determinism"]["uses"],
            "./.github/workflows/parallel-determinism.yml"
        );
    }
    let coverage = jobs(COVERAGE)?;
    assert!(
        text(running(&coverage["plan"], "ci:coverage plan")?, "if")
            .contains("!inputs.collect-only")
    );
    assert!(text(&coverage["measure"], "if").contains("!inputs.collect-only"));
    assert!(text(&coverage["report"], "if").contains("!inputs.measure-only"));
    assert!(!called_workflows("ci")?.contains("memory"));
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
                "changes policies code-checks binaries build-and-test determinism",
            )
            .output()?;
        Ok(output.status.success())
    };
    // GitHub calls a workflow whose unneeded jobs were skipped a success.
    assert!(passes(&[("grammars", "skipped"), ("editors", "skipped")])?);
    for job in ["build-and-test", "binaries", "determinism"] {
        for result in ["failure", "cancelled", "skipped"] {
            assert!(!passes(&[(job, result)])?, "{job} {result}");
        }
    }
    assert!(!passes(&[("grammars", "failure")])?);
    Ok(())
}

#[test]
fn merge_groups_use_their_own_commit_and_do_not_cancel() -> Result<()> {
    let workflow: Value = oneyaml::from_str(&read(".github/workflows/ci.yml")?)?;
    let concurrency = &workflow["concurrency"];
    assert!(
        text(concurrency, "group").contains("github.event_name == 'merge_group' && github.sha")
    );
    assert_eq!(
        concurrency["cancel-in-progress"],
        "${{ github.event_name == 'pull_request' }}"
    );
    let select = running(&workflow["jobs"]["changes"], "ci:select")?;
    assert_eq!(
        select["env"]["BEFORE"],
        "${{ github.event.merge_group.base_sha || github.event.before }}"
    );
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
fn compiler_cache_is_shared_by_debug_builds_and_adopted_on_main() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let debug = &binaries["debug"];
    assert_eq!(debug["env"]["CARGO_INCREMENTAL"], "0");
    assert!(debug["env"]["SCCACHE_CACHE_SIZE"].is_null());
    assert_eq!(debug["env"]["SCCACHE_CACHE_PROC_MACROS"], "1");
    let all = steps(debug)?;
    let position = |found: &Value| all.iter().position(|step| step == found);
    let restore = using(debug, "./.github/actions/setup-compiler-cache")?;
    let save = using(debug, "./.github/actions/save-compiler-cache")?;
    let make = running(debug, "ci:exact-build make")?;
    assert!(position(restore) < position(make) && position(make) < position(save));
    assert_eq!(restore["with"]["family"], "debug");
    assert_eq!(save["with"]["family"], "debug");
    assert_eq!(save["with"]["subject"], "debug");
    assert_eq!(save["with"]["label"], "Debug build");
    assert_eq!(save["continue-on-error"], true);
    assert!(text(save, "if").contains("!cancelled()"));
    assert!(
        steps(&binaries["release"])?
            .iter()
            .all(|step| !text(step, "uses").contains("cache"))
    );

    let ci = jobs(".github/workflows/ci.yml")?;
    assert!(ci["warm-compiler-cache"].is_null());
    assert!(ci["retire-caches"].is_null());
    let maintenance: Value = oneyaml::from_str(&read(CACHE)?)?;
    assert_eq!(
        maintenance["on"]["workflow_run"],
        json!({
            "workflows": ["CI"], "types": ["completed"], "branches": ["main"]
        })
    );
    let retire = &maintenance["jobs"]["retire-caches"];
    let adopt = using(retire, "./.github/actions/adopt-compiler-cache")?;
    assert_eq!(adopt["with"]["family"], "debug");
    let condition = text(retire, "if");
    for requirement in [
        "github.event.workflow_run.event == 'push'",
        "github.event.workflow_run.head_branch == 'main'",
        "github.event.workflow_run.head_repository.id == github.repository_id",
        "github.event.workflow_run.head_sha == github.sha",
        "github.event.workflow_run.conclusion != 'cancelled'",
    ] {
        assert!(condition.contains(requirement), "{condition}");
    }
    assert_eq!(retire["concurrency"]["group"], "ci-main-compiler-cache");
    assert_eq!(retire["concurrency"]["cancel-in-progress"], false);
    assert!(
        !ci["ci"]["needs"]
            .as_array()
            .context("required jobs")?
            .contains(&Value::from("retire-caches"))
    );
    Ok(())
}

/// Whether a job of the workflow `name`, or of one it calls, saves a cache
/// or uploads compiler objects for adoption. Shared setup actions don't count.
fn saves_a_cache(name: &str) -> Result<bool> {
    let mut workflows = called_workflows(name)?;
    workflows.insert(name.to_owned());
    for workflow in workflows {
        let text = read(&format!(".github/workflows/{workflow}.yml"))?;
        if text.contains("actions/cache/save@")
            || text.contains("Swatinem/rust-cache@")
            || text.contains("./.github/actions/save-compiler-cache")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Every writer must finish before the adoption and retirement of caches.
#[test]
fn old_caches_are_retired_after_every_job_that_saves_one() -> Result<()> {
    let ci = jobs(".github/workflows/ci.yml")?;
    let maintenance: Value = oneyaml::from_str(&read(CACHE)?)?;
    let retire = &maintenance["jobs"]["retire-caches"];
    assert_eq!(
        maintenance["on"]["workflow_run"]["workflows"],
        json!(["CI"])
    );
    assert_eq!(
        maintenance["on"]["workflow_run"]["types"],
        json!(["completed"])
    );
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
    for writer in ["binaries", "build-and-test", "coverage", "determinism"] {
        assert!(writers.contains(&writer), "{writers:?}");
    }
    // Completion of the whole CI run covers every writer, including those
    // outside the required result. Pending maintenance can be replaced
    // without changing the conclusion of any CI run.
    assert!(ci["retire-caches"].is_null());
    let required = ci["ci"]["needs"].as_array().context("required jobs")?;
    assert!(!required.contains(&Value::from("retire-caches")));
    // Pushes that arrive while it waits don't change the commit it adopts.
    let checkout = using(retire, "actions/checkout@")?;
    assert_eq!(
        checkout["with"]["ref"],
        "${{ github.event.workflow_run.head_sha }}"
    );
    let all = steps(retire)?;
    let run = running(retire, "ci:retire-caches")?;
    let position = |found: &Value| all.iter().position(|step| step == found);
    let mut families = BTreeSet::new();
    for adopt in all
        .iter()
        .filter(|step| text(step, "uses") == "./.github/actions/adopt-compiler-cache")
    {
        assert!(position(adopt) < position(run));
        assert_eq!(adopt["continue-on-error"], true);
        assert_eq!(
            adopt["with"]["source-run"],
            "${{ github.event.workflow_run.id }}"
        );
        assert_eq!(
            adopt["with"]["source-commit"],
            "${{ github.event.workflow_run.head_sha }}"
        );
        families.insert(text(&adopt["with"], "family"));
    }
    assert_eq!(families, BTreeSet::from(["debug", "coverage"]));
    assert!(text(run, "run").contains("--commit \"$(git rev-parse HEAD)\""));
    Ok(())
}

/// Each subject shares the compiler cache and contributes newly built objects.
#[test]
fn the_unit_jobs_share_compiler_objects_for_main_to_adopt() -> Result<()> {
    let coverage = jobs(COVERAGE)?;
    let measure = &coverage["measure"];
    assert!(coverage["build"].is_null());
    assert_eq!(measure["needs"], json!(["plan", "test-environment"]));
    assert!(text(measure, "if").contains("needs.plan.outputs.hit != 'true'"));
    assert_eq!(measure["env"]["CARGO_INCREMENTAL"], "0");
    assert!(measure["env"]["SCCACHE_CACHE_SIZE"].is_null());
    assert_eq!(measure["env"]["SCCACHE_CACHE_PROC_MACROS"], "1");
    let restore = using(measure, "./.github/actions/setup-compiler-cache")?;
    let save = using(measure, "./.github/actions/save-compiler-cache")?;
    let compile = running(measure, "ci:coverage measure")?;
    let verdict = running(measure, "test \"$(cat")?;
    let all = steps(measure)?;
    let position = |found: &Value| all.iter().position(|step| step == found);
    assert!(position(restore) < position(compile) && position(compile) < position(save));
    assert!(position(save) < position(verdict));
    assert_eq!(restore["with"]["family"], "coverage");
    assert_eq!(save["with"]["family"], "coverage");
    assert_eq!(save["with"]["subject"], "${{ matrix.part }}");
    assert_eq!(save["with"]["label"], "${{ matrix.name }}");
    assert_eq!(save["continue-on-error"], true);
    assert!(text(save, "if").contains("!cancelled()"));
    assert!(text(verdict, "if").contains("always()"));
    assert!(running(measure, "ci:coverage build").is_err());
    assert!(
        !steps(measure)?
            .iter()
            .any(|step| step["with"]["name"] == "${{ matrix.archive }}")
    );
    assert!(text(compile, "run").contains("--plan"));
    assert!(!text(compile, "run").contains("--archive"));
    let action: Value =
        oneyaml::from_str(&read(".github/actions/save-compiler-cache/action.yml")?)?;
    assert!(text(running(&action["runs"], "--show-stats")?, "run").contains("GITHUB_STEP_SUMMARY"));

    let ci = jobs(".github/workflows/ci.yml")?;
    assert!(ci["changes"]["outputs"]["coverage-cache"].is_null());
    assert!(ci["coverage"]["with"]["fill-cache"].is_null());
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
                    || uses.ends_with("-compiler-cache")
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

/// A run that finds the build of its commit installs no compiler. The mark
/// comes after the binaries, so it proves that they are there.
#[test]
fn an_exact_build_compiles_nothing_and_is_marked_last() -> Result<()> {
    let binaries = jobs(BINARIES)?;
    let debug = &binaries["debug"];
    let miss = "steps.restored.outputs.hit != 'true'";
    for command in [
        "rustup toolchain install",
        "cargo fetch",
        "ci:exact-build make",
    ] {
        assert!(
            text(running(debug, command)?, "if").contains(miss),
            "{command}"
        );
    }

    for action in [
        "./.github/actions/setup-compiler-cache",
        "./.github/actions/save-compiler-cache",
    ] {
        assert!(text(using(debug, action)?, "if").contains(miss), "{action}");
    }

    let find = running(debug, "ci:exact-build find")?;
    for variable in ["GH_TOKEN", "HEAD_REPO", "HEAD_BRANCH", "HEAD_SHA"] {
        assert!(find["env"][variable].is_string(), "{variable}");
    }
    let all = steps(debug)?;
    let named = |name: &str| all.iter().position(|step| step["with"]["name"] == name);
    let marked = named("${{ steps.exact.outputs.name }}").context("the mark")?;
    let binaries = named("debug-binaries").context("the upload of the binaries")?;
    assert!(binaries < marked);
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
