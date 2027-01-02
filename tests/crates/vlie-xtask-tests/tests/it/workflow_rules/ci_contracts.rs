// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contracts of CI, caching and reporting workflows.

use super::*;

/// REQ-9701: a project that the corpus doesn't list, such as a misspelled one,
/// is an error, and not a comparison that found nothing.
#[cfg(unix)]
#[test]
fn a_comparison_of_an_unknown_corpus_project_fails() -> Result<()> {
    let tasks: toml::Table = toml::from_str(&fs::read_to_string(repo_root()?.join("mise.toml"))?)?;
    let script = tasks["tasks"]["corpus-oracle"]["run"]
        .as_array()
        .and_then(|commands| commands.last()?.as_str())
        .context("the comparison of corpus-oracle")?;
    let dir = tempfile::tempdir()?;
    let programs = dir.path().join("target/release");
    fs::create_dir_all(&programs)?;
    vlie_test_support::write_executable(
        programs.join("vlie-corpus"),
        "#!/bin/sh\nif [ -n \"$LISTED\" ]; then echo \"$LISTED\"; else exit 1; fi\n",
    )?;
    vlie_test_support::write_executable(
        programs.join("vlie-oracle"),
        "#!/bin/sh\n[ \"$3\" = good ]\n",
    )?;
    for (listed, code) in [("good", 0), ("bad good", 1), ("", 1)] {
        let status = std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(dir.path())
            .env("LISTED", listed)
            .env("usage_project", "a")
            .status()?;
        assert_eq!(status.code(), Some(code), "{listed:?}");
    }
    Ok(())
}

/// What a pull request or a merge group saves, no other run can read, and it
/// counts against the quota of all. The first job of a run saves the two that
/// its later jobs restore.
#[test]
fn only_main_saves_caches() -> Result<()> {
    every_step("caches saved off main", |step| {
        let mut problems = Vec::new();
        let condition = step.text("if");
        let shared = [
            "steps.runner.outputs",
            "steps.jdk.outputs",
            "steps.gold.outputs",
        ];
        if step.uses("actions/cache/save")
            && step.path != ".github/actions/setup-xtask/action.yml"
            && !condition.contains("github.ref == 'refs/heads/main'")
            && !shared.iter().any(|step| condition.contains(step))
        {
            problems.push(format!("saves with the condition `{condition}`"));
        }
        if step.uses("actions/cache") {
            problems.push("restores and saves in one step".to_owned());
        }
        if step.uses("Swatinem/rust-cache") {
            let save = &step.value["with"]["save-if"];
            if save != false && save != "false" && !save.to_string().contains("refs/heads/main") {
                problems.push("rust-cache saves everywhere".to_owned());
            }
        }
        problems
    })
}

/// An expression in a script is pasted into it before the shell reads it.
#[test]
fn a_script_holds_no_text_of_the_event() -> Result<()> {
    let text = Regex::new(r"\$\{\{[^}]*(?:github\.event|github\.head_ref|inputs\.)[^}]*\}\}")?;
    every_step("expressions in scripts", |step| {
        let found = text.find_iter(step.text("run"));
        found.map(|found| found.as_str().to_owned()).collect()
    })
}

/// Every archive a lock file names has a checksum.
#[test]
fn locked_tools_have_checksums() -> Result<()> {
    let root = repo_root()?;
    let mut locks = vec![root.join("mise.lock")];
    for parent in ["editors", "tests/toolchains"] {
        for entry in fs::read_dir(root.join(parent))? {
            locks.push(entry?.path().join("mise.lock"));
        }
    }
    let mut checked = 0;
    for lock in locks.iter().filter(|lock| lock.is_file()) {
        let text = fs::read_to_string(lock)?;
        for entry in text
            .split("\n\n")
            .filter(|entry| entry.contains("\nurl = "))
        {
            checked += 1;
            let checksum = entry.lines().any(|line| {
                line.starts_with("checksum = \"sha256:") || line.starts_with("checksum = \"sha512:")
            });
            assert!(checksum, "{}: {entry}", lock.display());
        }
    }
    assert!(checked > 50, "only {checked} archives");
    Ok(())
}

/// `download-artifact` unpacks the only match of a pattern without its folder,
/// and a run may have no other artifact of a report's pattern, as a push to
/// `main` does. The reports are then found only when asked for by name.
#[test]
fn the_run_reports_download_the_coverage_reports_by_name() -> Result<()> {
    let definitions = definitions()?;
    for path in ["ci.yml", "nightly.yml", "release-prepare.yml"] {
        let workflow = definitions
            .iter()
            .find(|definition| definition.path.ends_with(&format!("workflows/{path}")))
            .context("a workflow")?;
        let steps = workflow.value["jobs"]["report"]["steps"]
            .as_array()
            .with_context(|| format!("{path} has no report steps"))?;
        let named = steps.iter().any(|step| {
            step["with"]["name"] == "coverage-report"
                && step["with"]["path"] == "${{ runner.temp }}/artifacts/coverage-report"
        });
        assert!(named, "{path}");
        for step in steps {
            let pattern = step["with"]["pattern"].as_str().unwrap_or_default();
            assert!(!pattern.contains("coverage-report"), "{path}: {pattern}");
        }
    }
    Ok(())
}

/// The report is advisory. The required verdict and coverage figures come
/// from the same subject test runs.
#[test]
fn coverage_report_is_advisory_and_the_verdict_uses_subject_parts() -> Result<()> {
    let definitions = definitions()?;
    let find = |path: &str| {
        definitions
            .iter()
            .find(|definition| definition.path.ends_with(path))
            .context("a workflow")
    };
    let required = &find("workflows/ci.yml")?.value["jobs"]["ci"]["needs"];
    let required = required.as_array().context("needs")?;
    assert!(
        !required.iter().any(|job| job == "coverage"),
        "{required:?}"
    );
    assert!(required.iter().any(|job| job == "build-and-test"));
    let tests = &find("workflows/build-and-test.yml")?.value["jobs"]["instrumented"];
    assert_eq!(tests["uses"], "./.github/workflows/coverage.yml");
    assert_eq!(tests["with"]["measure-only"], true);
    let coverage = find("workflows/coverage.yml")?;
    let report = &coverage.value["jobs"]["report"];
    assert_eq!(
        report["outputs"]["check"],
        "${{ steps.compare.outputs.coverage_check }}"
    );
    assert_eq!(
        report["outputs"]["status"],
        "${{ steps.compare.outputs.coverage_status }}"
    );
    let result = &coverage.value["jobs"]["coverage-result"];
    assert_eq!(result["needs"], "report");
    assert_eq!(
        result["name"],
        "${{ needs.report.outputs.check || 'Coverage: not comparable' }}"
    );
    assert!(
        result["if"]
            .as_str()
            .context("coverage result condition")?
            .contains("!inputs.measure-only")
    );
    let measure = &coverage.value["jobs"]["measure"];
    let measure_steps = measure["steps"].as_array().context("measure steps")?;
    let verdict = measure_steps
        .iter()
        .find(|step| step["name"] == "Verify the test verdict")
        .context("required verdict")?;
    assert_eq!(
        verdict["run"],
        "test \"$(cat \"$RUNNER_TEMP/test-verdict\")\" = passed"
    );
    assert_eq!(verdict["if"], "${{ always() && !cancelled() }}");
    let report_steps = report["steps"].as_array().context("report steps")?;
    assert!(
        report_steps
            .iter()
            .any(|step| step["with"]["name"] == "coverage-plan")
    );
    assert!(
        report_steps
            .iter()
            .any(|step| step["with"]["pattern"] == "coverage-part-*")
    );
    assert!(report_steps.iter().all(|step| {
        step["run"]
            .as_str()
            .is_none_or(|run| !run.contains("ci:coverage measure") && !run.contains("cargo "))
    }));
    let uploads: BTreeSet<_> = coverage
        .steps()
        .iter()
        .filter(|step| step.uses("actions/upload-artifact"))
        .filter_map(|step| step.value["with"]["path"].as_str())
        .collect();
    let allowed = BTreeSet::from([
        "${{ runner.temp }}/parts/",
        "${{ runner.temp }}/plan.json",
        "${{ runner.temp }}/report/",
    ]);
    assert_eq!(uploads, allowed);
    Ok(())
}

#[test]
fn mutation_reporting_is_manual_and_keeps_failed_outcomes() -> Result<()> {
    let definitions = definitions()?;
    let mutation = definitions
        .iter()
        .find(|definition| definition.path.ends_with("workflows/mutation.yml"))
        .context("mutation workflow")?;
    let triggers = mutation.value["on"].as_object().context("manual trigger")?;
    assert_eq!(
        triggers.keys().map(String::as_str).collect::<Vec<_>>(),
        ["workflow_dispatch"]
    );
    let inputs = &triggers["workflow_dispatch"]["inputs"];
    for input in ["packages", "test-packages"] {
        assert_eq!(inputs[input]["required"], true);
    }
    let steps = mutation.steps();
    let selection = steps
        .iter()
        .find(|step| step.text("id") == "selection")
        .context("mutation selection")?;
    assert_eq!(selection.text("run"), "mise run ci:mutation --plan");
    let mutate = steps
        .iter()
        .find(|step| step.text("id") == "mutate")
        .context("mutation run")?;
    assert_eq!(mutate.text("run"), "mise run ci:mutation");
    assert_eq!(
        mutate.value["env"]["MUTATION_OUTPUT"],
        "${{ runner.temp }}/mutation"
    );
    assert!(
        mutation.value["jobs"]["mutation"]["env"]
            .get("MUTATION_OUTPUT")
            .is_none()
    );
    assert!(
        steps
            .iter()
            .any(|step| step.text("run")
                == "tools/attempt.sh \"Rust packages\" cargo fetch --locked")
    );
    assert!(
        steps
            .iter()
            .any(|step| step.text("uses") == "./.github/actions/setup-mise"
                && step.value["with"]["tools"] == "${{ steps.selection.outputs.mise }}")
    );
    let upload = mutation
        .steps()
        .into_iter()
        .find(|step| step.uses("actions/upload-artifact"))
        .context("report upload")?;
    assert_eq!(upload.value["with"]["name"], "mutation-report");
    assert_eq!(
        upload.text("if"),
        "${{ !cancelled() && steps.mutate.outcome != 'skipped' }}"
    );
    for step in &steps {
        // The serialized tools output represents an array. A substring
        // match for `gradle` would also select the distinct `gradle-5` pin.
        for expression in [
            step.text("if"),
            step.value["with"]["gold"].as_str().unwrap_or_default(),
        ] {
            if expression.contains("steps.selection.outputs.tools") {
                assert!(
                    expression.contains("contains(fromJSON(steps.selection.outputs.tools),"),
                    "{expression}"
                );
            }
        }
    }
    assert!(
        definitions
            .iter()
            .flat_map(Definition::jobs)
            .all(|(_, job)| job["uses"] != "./.github/workflows/mutation.yml")
    );
    Ok(())
}
