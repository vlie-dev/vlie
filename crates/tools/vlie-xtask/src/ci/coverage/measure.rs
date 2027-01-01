// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs one job of the plan under `cargo llvm-cov`, which builds an
//! instrumented copy in a target folder of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;
use regex::Regex;

use super::export;
use super::model::{Files, Measured, Part};
use super::source::Counted;
use crate::ci::exact_build::build_test_programs;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::TESTSUITE;
use vlie_xtask_verify::verify::coverage_plan::{Job, Plan, Suite, Work, fixtures};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;

/// The nextest profile of the unit tests.
const PROFILE: &str = "coverage";

#[derive(Args)]
pub(super) struct MeasureArgs {
    /// The plan that `plan` wrote.
    #[arg(long)]
    plan: PathBuf,
    /// The name of the job of the plan.
    #[arg(long, env = "COVERAGE_JOB")]
    job: String,
    /// The folder for the parts.
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: &MeasureArgs) -> Result<()> {
    let root = workspace_root()?;
    let plan = read_plan(&args.plan)?;
    super::ensure_checked_out(&plan)?;
    let job = plan
        .jobs
        .iter()
        .find(|job| job.name == args.job)
        .with_context(|| format!("the plan has no job {}", args.job))?;
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    let dirs: Vec<_> = plan.crates.values().map(|info| info.dir.as_str()).collect();
    let counted = Counted::read(&root, &dirs)?;
    match &job.work {
        Work::Unit { crates } => unit(&root, &plan, job, crates, &counted, &args.out),
        Work::Gold { .. } => gold(&root, &plan, job, &counted, &args.out),
    }
}

/// Builds what the unit jobs build and runs no test, so that a run on `main`
/// can fill their compiler cache.
pub(super) fn build() -> Result<()> {
    let root = workspace_root()?;
    for krate in &WorkspaceGraph::load(&root)?.all_packages {
        println!("::group::{krate}");
        let mut command = nextest(&root, krate);
        command.args(["--filterset", "none()"]);
        let built = succeed(command, "cargo llvm-cov nextest");
        println!("::endgroup::");
        built.with_context(|| format!("building the unit tests of {krate}"))?;
    }
    Ok(())
}

pub(super) fn read_plan(path: &Path) -> Result<Plan> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

fn llvm_cov(root: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.arg("llvm-cov").current_dir(root);
    command
}

fn succeed(mut command: Command, what: &str) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {what}"))?;
    ensure!(status.success(), "{what} failed");
    Ok(())
}

/// The instrumented build of the unit tests of `krate` and the run of those
/// that the caller selects. Every target is built, so a unit test finds the
/// programs of its crate.
fn nextest(root: &Path, krate: &str) -> Command {
    let mut command = llvm_cov(root);
    command.args(["nextest", "--locked", "--no-report", "--profile"]);
    command.args([PROFILE, "--no-tests=pass", "--package", krate]);
    command
}

/// The external programs of a test crate are outside its instrumented
/// build. Give its tests the paths of the ordinary programs Cargo built.
fn test_program_environment(command: &mut Command, programs: &BTreeMap<String, PathBuf>) {
    for (name, path) in programs {
        command.env(format!("CARGO_BIN_EXE_{name}"), path);
    }
}

/// Removes what earlier runs of this job measured, so a part holds its own
/// run alone. The build stays.
fn clean(root: &Path) -> Result<()> {
    let mut command = llvm_cov(root);
    command.args(["clean", "--profraw-only"]);
    succeed(command, "cargo llvm-cov clean")
}

/// The counted files of the packages, as the last runs covered them.
fn report(root: &Path, packages: &[&str], counted: &Counted, scratch: &Path) -> Result<Files> {
    for (format, file) in [("--json", "export.json"), ("--lcov", "export.lcov")] {
        let mut command = llvm_cov(root);
        command.args(["report", "--locked", format, "--output-path"]);
        command.arg(scratch.join(file));
        for package in packages {
            command.args(["--package", package]);
        }
        succeed(command, "cargo llvm-cov report")?;
    }
    let json = std::fs::read(scratch.join("export.json")).context("reading the JSON export")?;
    let lcov =
        std::fs::read_to_string(scratch.join("export.lcov")).context("reading the LCOV export")?;
    let mut files = export::read(root, &json, &lcov)?;
    counted.filter(&mut files);
    Ok(files)
}

fn write_part(out: &Path, name: &str, part: &Part) -> Result<()> {
    let path = out.join(format!("{name}.json"));
    std::fs::write(&path, serde_json::to_string(part)?)
        .with_context(|| format!("writing {}", path.display()))
}

/// The tests that ran and the seconds they took, of nextest's `JUnit` file.
fn times(junit: &str) -> Result<(u64, f64)> {
    let head = Regex::new(r"<testsuites\b[^>]*>")?
        .find(junit)
        .context("the test results have no `testsuites`")?
        .as_str();
    let value = |name: &str| -> Result<&str> {
        let found = Regex::new(&format!(r#"\s{name}="([^"]*)""#))?.captures(head);
        let found = found.with_context(|| format!("the test results have no `{name}`"))?;
        Ok(found.get(1).map_or("", |value| value.as_str()))
    };
    Ok((value("tests")?.parse()?, value("time")?.parse()?))
}

/// Where nextest writes the results of the profile: its store directory is
/// relative to the workspace, whatever the target directory of the build.
fn junit_path(root: &Path) -> Result<PathBuf> {
    let path = root.join(".config/nextest.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let config: toml::Table = toml::from_str(&text).context("parsing .config/nextest.toml")?;
    let value = |keys: &[&str]| {
        let mut found = config.get(keys[0])?;
        for key in &keys[1..] {
            found = found.get(key)?;
        }
        found.as_str()
    };
    let store = value(&["store", "dir"]).unwrap_or("target/nextest");
    let file = value(&["profile", PROFILE, "junit", "path"])
        .context("the nextest profile of coverage writes no results")?;
    Ok(root.join(store).join(PROFILE).join(file))
}

/// The tests and seconds that the run of `krate` left at `junit`. A crate that
/// has tests must have both.
fn verified_times(junit: &Path, krate: &str, has_tests: bool) -> Result<(u64, f64)> {
    let (tests, seconds) = match std::fs::read_to_string(junit) {
        Ok(text) => times(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            ensure!(!has_tests, "the tests of {krate} left no results");
            (0, 0.0)
        }
        Err(error) => return Err(error).context("reading the test results"),
    };
    ensure!(!has_tests || tests > 0, "no test of {krate} ran");
    Ok((tests, seconds))
}

/// The tests of the integration test targets of `krate`, as their harnesses
/// list them. The instrumented build of the unit tests has them already.
fn integration_tests(root: &Path, krate: &str, targets: &[String]) -> Result<u64> {
    if targets.is_empty() {
        return Ok(0);
    }
    let mut command = llvm_cov(root);
    command.args(["test", "--locked", "--no-report", "--package", krate]);
    for target in targets {
        command.args(["--test", target]);
    }
    command.args(["--", "--list"]);
    let output = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("listing the integration tests")?;
    ensure!(
        output.status.success(),
        "listing the integration tests failed"
    );
    let listed = String::from_utf8_lossy(&output.stdout);
    Ok(listed
        .lines()
        .filter(|line| line.ends_with(": test"))
        .count() as u64)
}

fn unit(
    root: &Path,
    plan: &Plan,
    job: &Job,
    crates: &[String],
    counted: &Counted,
    out: &Path,
) -> Result<()> {
    let scratch = tempfile::tempdir().context("creating a folder")?;
    let mut failed = Vec::new();
    let junit = junit_path(root)?;
    let graph = WorkspaceGraph::load(root)?;
    for krate in crates {
        let info = plan.crates.get(krate).context("an unknown crate")?;
        println!("::group::{krate}");
        clean(root)?;
        if junit.is_file() {
            std::fs::remove_file(&junit).context("removing the earlier test results")?;
        }
        // The tests of the libraries and binaries run alone.
        let mut command = nextest(root, krate);
        command.args(["--filterset", "kind(lib) | kind(bin)"]);
        let has_tests = counted.has_tests(&info.prefix());
        if has_tests {
            let programs = build_test_programs(root, &graph.test_programs(krate)?)?;
            test_program_environment(&mut command, &programs);
        }
        let passed = succeed(command, "cargo llvm-cov nextest");
        println!("::endgroup::");
        if let Err(error) = passed {
            println!("::error::the unit tests of {krate}: {error:#}");
            failed.push(krate.as_str());
            continue;
        }
        let (tests, seconds) = verified_times(&junit, krate, has_tests)?;
        let mut files = report(root, &[krate.as_str()], counted, scratch.path())?;
        files.retain(|path, _| crate_of(plan, path) == Some(krate.as_str()));
        let integration = integration_tests(root, krate, &info.integration_targets)?;
        let part = Part {
            commit: plan.commit.clone(),
            tree: plan.tree.clone(),
            job: job.name.clone(),
            measured: Measured::Unit {
                krate: krate.clone(),
                tests,
                seconds,
                integration,
            },
            files,
        };
        write_part(out, &format!("{}-{krate}", job.name), &part)?;
    }
    ensure!(failed.is_empty(), "not measured: {}", failed.join(", "));
    Ok(())
}

/// The crate that a file belongs to: the one with the longest folder of
/// sources that holds it.
pub(super) fn crate_of<'a>(plan: &'a Plan, path: &str) -> Option<&'a str> {
    plan.crates
        .iter()
        .filter(|(_, info)| path.starts_with(&info.prefix()))
        .max_by_key(|(_, info)| info.dir.len())
        .map(|(name, _)| name.as_str())
}

fn gold(root: &Path, plan: &Plan, job: &Job, counted: &Counted, out: &Path) -> Result<()> {
    let Work::Gold {
        suite,
        ref language,
        shard,
        shards,
    } = job.work
    else {
        anyhow::bail!("{} is no gold job", job.name);
    };
    // Fixtures that follow each other cost about the same, so they are dealt
    // out in turn.
    let share: Vec<_> = fixtures(root, suite, language)?
        .into_iter()
        .skip(shard - 1)
        .step_by(shards)
        .collect();
    ensure!(!share.is_empty(), "{} has no fixture", job.name);
    let scratch = tempfile::tempdir().context("creating a folder")?;
    clean(root)?;
    let mut command = llvm_cov(root);
    command.args(["test", "--locked", "--no-report", "--package", TESTSUITE]);
    if suite == Suite::Layers {
        command.args(["--test", "layers", "--"]);
        for other in ["java", "kotlin"].iter().filter(|other| *other != language) {
            command.args(["--skip", &format!("/{other}/")]);
        }
    } else {
        let list = scratch.path().join("fixtures.txt");
        std::fs::write(&list, share.join("\n") + "\n").context("writing the fixtures")?;
        command.env("VLIE_GOLD_ONLY", &list);
        command.args(["--test", "diagnostics"]);
    }
    succeed(command, "cargo llvm-cov test")?;
    let packages: Vec<_> = plan.crates.keys().map(String::as_str).collect();
    let mut files = report(root, &packages, counted, scratch.path())?;
    files.retain(|path, _| {
        crate_of(plan, path)
            .and_then(|krate| plan.crates.get(krate))
            .is_some_and(|info| !info.test_crate)
    });
    let part = Part {
        commit: plan.commit.clone(),
        tree: plan.tree.clone(),
        job: job.name.clone(),
        measured: Measured::Gold {
            fixtures: share.len() as u64,
        },
        files,
    };
    write_part(out, &job.name, &part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_are_read_from_the_head_of_the_results() {
        let junit = "<?xml version=\"1.0\"?>\n<testsuites name=\"nextest-run\" tests=\"12\" \
                     failures=\"0\" time=\"3.25\">\n<testsuite tests=\"1\" time=\"9\"/>\n";
        assert_eq!(times(junit).expect("times"), (12, 3.25));
        assert!(times("<testsuite/>").is_err());
    }

    #[test]
    fn missing_results_are_only_right_for_a_crate_without_tests() {
        let folder = tempfile::tempdir().expect("a folder");
        let junit = folder.path().join("junit.xml");
        assert_eq!(verified_times(&junit, "a", false).expect("none"), (0, 0.0));
        assert!(verified_times(&junit, "a", true).is_err());
        std::fs::write(&junit, "<testsuites tests=\"0\" time=\"0.1\">").expect("a file");
        assert!(verified_times(&junit, "a", true).is_err());
        assert!(verified_times(&junit, "a", false).is_ok());
    }

    #[test]
    fn the_results_are_where_the_nextest_configuration_puts_them() {
        let root = workspace_root().expect("the root");
        let path = junit_path(&root).expect("a path");
        assert_eq!(path, root.join("target/nextest/coverage/junit.xml"));
        let mut command = nextest(&root, "vlie-xtask-release");
        let path = root.join("target/debug/xtask-test-stub");
        test_program_environment(
            &mut command,
            &BTreeMap::from([("xtask-test-stub".to_owned(), path.clone())]),
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "CARGO_BIN_EXE_xtask-test-stub"
                    && value == Some(path.as_os_str()))
        );
    }
}
