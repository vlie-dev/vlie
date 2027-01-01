// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds each job's instrumented tests and measures their single run.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::Args;
use sha2::{Digest, Sha256};

use super::export;
use super::model::{Files, Measured, Part};
use super::source::Counted;
use crate::ci::exact_build::Built;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::TESTSUITE;
use vlie_xtask_verify::verify::coverage_plan::{Job, Plan, Suite, Work, fixtures};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::jobs::{TestList, subjects};

/// The nextest profile of the unit tests.
const PROFILE: &str = "coverage";

#[derive(Args)]
pub struct MeasureArgs {
    /// The plan that `plan` wrote.
    #[arg(long)]
    plan: PathBuf,
    /// The name of the job of the plan.
    #[arg(long, env = "COVERAGE_JOB")]
    job: String,
    /// Written as soon as the required tests pass, before coverage export.
    #[arg(long)]
    verdict: Option<PathBuf>,
    /// The folder for the parts.
    #[arg(long)]
    out: PathBuf,
}

pub fn run(args: &MeasureArgs) -> Result<()> {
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
        Work::Unit { .. } => unit(
            &root,
            &plan,
            job,
            &counted,
            &args.out,
            args.verdict.as_deref(),
        ),
        Work::Gold { .. } => gold(
            &root,
            &plan,
            job,
            &counted,
            &args.out,
            args.verdict.as_deref(),
        ),
    }
}

/// The flags and target directory cargo-llvm-cov uses, also for fixture
/// programs built with ordinary Cargo commands.
fn coverage_environment(root: &Path) -> Result<BTreeMap<String, String>> {
    // No earlier job has created the coverage target in this checkout.
    std::fs::create_dir_all(root.join("target/llvm-cov-target"))?;
    let mut command = Command::new("bash");
    command.args(["-c", "set -euo pipefail; coverage_env=$(cargo llvm-cov show-env --sh --remap-path-prefix); eval \"$coverage_env\"; env -0"]).current_dir(root);
    let bytes = captured(command, "reading the instrumented build environment")?;
    let text = String::from_utf8(bytes)?;
    let environment: BTreeMap<String, String> = text
        .split('\0')
        .filter_map(|entry| {
            entry
                .split_once('=')
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
        })
        .collect();
    // Honor an explicitly configured target or profile directory as well.
    if let Some(target) = environment.get("CARGO_TARGET_DIR") {
        std::fs::create_dir_all(root.join(target))?;
    }
    if let Some(profile) = environment.get("LLVM_PROFILE_FILE")
        && let Some(parent) = Path::new(profile).parent()
    {
        std::fs::create_dir_all(root.join(parent))?;
    }
    Ok(environment)
}

fn captured(mut command: Command, what: &str) -> Result<Vec<u8>> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {what}"))?;
    ensure!(output.status.success(), "{what} failed");
    Ok(output.stdout)
}

fn package_filter(crates: &[String]) -> String {
    let filters: Vec<_> = crates
        .iter()
        .map(|name| format!("package(={name})"))
        .collect();
    format!(
        "({}) and not (package(={TESTSUITE}) and (binary(=diagnostics) or binary(=layers)))",
        filters.join(" or ")
    )
}

pub fn read_plan(path: &Path) -> Result<Plan> {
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

/// Add the exact Cargo package roots to a test compilation or run.
fn packages(command: &mut Command, crates: &[String]) {
    for krate in crates {
        command.args(["-p", krate]);
    }
}

/// The testsuite has two separate gold harnesses. Select all ordinary targets
/// explicitly in its unit job so Cargo never compiles either gold runner there.
fn unit_targets(command: &mut Command, graph: &WorkspaceGraph, crates: &[String]) {
    if !crates.iter().any(|krate| krate == TESTSUITE) {
        return;
    }
    command.args(["--lib", "--bins"]);
    let targets: BTreeSet<_> = crates
        .iter()
        .flat_map(|krate| graph.integration_targets.get(krate).into_iter().flatten())
        .collect();
    for target in targets {
        command.args(["--test", target]);
    }
}

/// The job's unfiltered nextest inventory, excluding the default-filtered
/// gold runners and ignored tests. This compiles just its own test packages.
pub fn nextest_list(root: &Path, crates: &[String]) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(root).args([
        "nextest",
        "list",
        "--locked",
        "--profile",
        PROFILE,
        "--message-format",
        "json",
    ]);
    packages(&mut command, crates);
    command
}

/// Run only this job's packages and filter, using the same instrumented
/// environment as its listing, so Cargo reuses the already built tests.
pub fn nextest(root: &Path, crates: &[String], filter: &str) -> Command {
    let mut command = Command::new("cargo");
    command.current_dir(root).args([
        "nextest",
        "run",
        "--locked",
        "--profile",
        PROFILE,
        "--no-tests=fail",
    ]);
    packages(&mut command, crates);
    command.args(["--filterset", filter]);
    command.env("VLIE_TEST_EXACT_BUILD", "1");
    command
}

/// The test identities owed by this job. Each locally built test must have
/// exactly one configured subject, even when its package has several jobs.
pub fn expected_unit_tests(
    root: &Path,
    graph: &WorkspaceGraph,
    job: &Job,
    list: &TestList,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let Work::Unit { crates } = &job.work else {
        anyhow::bail!("{} is no unit job", job.name);
    };
    let selected: BTreeSet<_> = crates.iter().cloned().collect();
    let listed: BTreeSet<_> = list.crates().into_keys().map(str::to_owned).collect();
    ensure!(
        listed == selected,
        "the local inventory has packages {listed:?}, expected {selected:?}"
    );
    let jobs = subjects::jobs(root, list, graph, &selected)?;
    let actual = jobs
        .into_iter()
        .find(|candidate| candidate.name == job.name)
        .with_context(|| format!("{} has no runnable test", job.name))?;
    ensure!(
        actual.filter == job.filter && actual.partition == job.partition,
        "{} has a different filter from the configured subject",
        job.name
    );
    ensure!(
        actual.test_ids.keys().cloned().collect::<BTreeSet<_>>() == selected,
        "{} has a package without a runnable test",
        job.name
    );
    Ok(actual.test_ids)
}

/// Build precisely the external executable targets declared by these tests.
/// They use the same coverage flags so executions in subprocesses contribute
/// to the unit report.
fn fixture_programs(
    root: &Path,
    graph: &WorkspaceGraph,
    crates: &[String],
    environment: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, PathBuf>> {
    let mut required = BTreeMap::<String, BTreeSet<String>>::new();
    for krate in crates {
        for (name, owner) in graph.test_programs(krate)? {
            required
                .entry(owner.to_owned())
                .or_default()
                .insert(name.to_owned());
        }
    }
    let mut programs = BTreeMap::new();
    for (owner, names) in required {
        let mut command = Command::new("cargo");
        command.current_dir(root).envs(environment).args([
            "build",
            "--locked",
            "-p",
            &owner,
            "--message-format=json-render-diagnostics",
        ]);
        for name in &names {
            command.args(["--bin", name]);
        }
        let built = Built::parse(&captured(
            command,
            "building the instrumented fixture programs",
        )?)?;
        for name in names {
            let path = built
                .programs
                .get(&name)
                .with_context(|| format!("missing instrumented program {name}"))?;
            programs.insert(name, path.clone());
        }
    }
    Ok(programs)
}

/// The external programs of a test crate are outside its instrumented
/// build. Give its tests the paths of the ordinary programs Cargo built.
pub fn test_program_environment(command: &mut Command, programs: &BTreeMap<String, PathBuf>) {
    for (name, path) in programs {
        command.env(format!("CARGO_BIN_EXE_{name}"), path);
    }
}

/// Removes what earlier runs of this job measured, so a part holds its own
/// run alone. The build stays.
fn clean(root: &Path, environment: &BTreeMap<String, String>) -> Result<()> {
    let mut command = llvm_cov(root);
    command.envs(environment);
    command.args(["clean", "--profraw-only"]);
    succeed(command, "cargo llvm-cov clean")
}

/// The counted files of the packages, as the last runs covered them.
fn report(
    root: &Path,
    counted: &Counted,
    scratch: &Path,
    objects: &[PathBuf],
    environment: &BTreeMap<String, String>,
) -> Result<(Files, u64)> {
    // cargo-llvm-cov can reuse an existing merged profile when no raw
    // profile exists. A measurement must instead be of this test run.
    let profile = environment
        .get("LLVM_PROFILE_FILE")
        .context("no profile path")?;
    let folder = root.join(Path::new(profile).parent().context("no profile folder")?);
    let mut has_raw = false;
    for entry in std::fs::read_dir(&folder)? {
        if entry?
            .path()
            .extension()
            .is_some_and(|ext| ext == "profraw")
        {
            has_raw = true;
            break;
        }
    }
    ensure!(has_raw, "no raw profiles in {}", folder.display());
    let mut damaged = BTreeSet::new();
    for (format, file) in [("--json", "export.json"), ("--lcov", "export.lcov")] {
        let mut command = llvm_cov(root);
        command.envs(environment);
        command.args([
            "report",
            "--locked",
            "--workspace",
            "--remap-path-prefix",
            "--no-default-ignore-filename-regex",
            "--failure-mode",
            "all",
            format,
            "--output-path",
        ]);
        command.arg(scratch.join(file));
        for object in objects {
            command.arg("--object").arg(object);
        }
        let output = command
            .stdout(Stdio::inherit())
            .output()
            .context("running cargo llvm-cov report")?;
        std::io::stderr().write_all(&output.stderr)?;
        // llvm-profdata reports each rejected input by path on stderr,
        // even on a successful merge. Both exports merge the same inputs.
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            if let Some((path, reason)) = line
                .strip_prefix("warning: ")
                .and_then(|line| line.split_once(".profraw: "))
                && damaged.insert(path.to_owned())
            {
                writeln!(
                    std::io::stdout(),
                    "::warning::Damaged coverage profile {path}.profraw: {reason}"
                )?;
            }
        }
        ensure!(output.status.success(), "cargo llvm-cov report failed");
    }
    let json = std::fs::read(scratch.join("export.json")).context("reading the JSON export")?;
    let lcov =
        std::fs::read_to_string(scratch.join("export.lcov")).context("reading the LCOV export")?;
    let mut files = export::read(root, &json, &lcov)?;
    counted.filter(&mut files);
    Ok((files, damaged.len() as u64))
}

fn write_part(out: &Path, name: &str, part: &Part) -> Result<()> {
    // The part records its human-readable job name. File names must also
    // work when that name contains a slash or another path separator.
    let path = out.join(format!("{:x}.json", Sha256::digest(name.as_bytes())));
    std::fs::write(&path, serde_json::to_string(part)?)
        .with_context(|| format!("writing {}", path.display()))
}

/// The aggregate test count and elapsed time recorded by nextest's JUnit report.
pub fn times(junit: &str) -> Result<(u64, f64)> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())
}

fn summary(head: roxmltree::Node<'_, '_>) -> Result<(u64, f64)> {
    ensure!(
        head.has_tag_name("testsuites"),
        "the test results have no `testsuites`"
    );
    let tests = head
        .attribute("tests")
        .context("the test results have no `tests`")?
        .parse()?;
    let seconds = head
        .attribute("time")
        .context("the test results have no `time`")?
        .parse()?;
    Ok((tests, seconds))
}

/// Where nextest writes the results of the profile: its store directory is
/// relative to the workspace, whatever the target directory of the build.
pub fn junit_path(root: &Path) -> Result<PathBuf> {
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

/// Reads the local test results and requires at least one test from
/// each unpartitioned package known to provide tests.
pub fn read_unit_times(
    junit: &Path,
    plan: &Plan,
    crates: &[String],
    required: &BTreeSet<String>,
) -> Result<BTreeMap<String, (u64, f64, u64)>> {
    let counts = match std::fs::read_to_string(junit) {
        Ok(text) => unit_times(&text, plan, crates)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => crates
            .iter()
            .map(|name| (name.clone(), (0, 0.0, 0)))
            .collect(),
        Err(error) => return Err(error).context("reading the test results"),
    };
    for krate in required {
        ensure!(
            counts.get(krate).is_some_and(|(tests, _, _)| *tests > 0),
            "no test of {krate} ran"
        );
    }
    Ok(counts)
}

/// Results are grouped by nextest's binary ID (`package::target`), not
/// by the executable file name. Count integration test targets as well: the
/// relocated unit tests live in companion integration-test targets.
pub fn unit_times(
    junit: &str,
    plan: &Plan,
    crates: &[String],
) -> Result<BTreeMap<String, (u64, f64, u64)>> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())?;
    let mut results: BTreeMap<String, (u64, f64, u64)> = crates
        .iter()
        .map(|name| (name.clone(), (0, 0.0, 0)))
        .collect();
    for suite in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("testsuite"))
    {
        let id = suite.attribute("name").context("test suite has no name")?;
        let (package, target) = id.split_once("::").unwrap_or((id, ""));
        let entry = results
            .get_mut(package)
            .with_context(|| format!("unplanned suite {id}"))?;
        let integration = plan.crates[package]
            .integration_targets
            .iter()
            .any(|name| name == target);
        for case in suite.children().filter(|n| n.has_tag_name("testcase")) {
            if case.children().any(|n| n.has_tag_name("skipped")) {
                continue;
            }
            entry.0 += 1;
            entry.1 += case
                .attribute("time")
                .context("test has no time")?
                .parse::<f64>()?;
            entry.2 += u64::from(integration);
        }
    }
    Ok(results)
}

/// The exact names of all executed tests for each package, including target IDs.
pub fn unit_test_ids(junit: &str) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())?;
    let mut results: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for suite in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("testsuite"))
    {
        let id = suite.attribute("name").context("test suite has no name")?;
        let package = id.split_once("::").map_or(id, |(package, _)| package);
        let names = results.entry(package.to_owned()).or_default();
        for case in suite.children().filter(|n| n.has_tag_name("testcase")) {
            if case.children().any(|n| n.has_tag_name("skipped")) {
                continue;
            }
            let name = case.attribute("name").context("test case has no name")?;
            ensure!(
                names.insert(format!("{id}::{name}")),
                "test {id}::{name} ran twice"
            );
        }
    }
    Ok(results)
}

fn unit(
    root: &Path,
    plan: &Plan,
    job: &Job,
    counted: &Counted,
    out: &Path,
    verdict: Option<&Path>,
) -> Result<()> {
    let Work::Unit { crates } = &job.work else {
        anyhow::bail!("{} is no unit job", job.name);
    };
    let scratch = tempfile::tempdir().context("creating a folder")?;
    let junit = junit_path(root)?;
    std::fs::create_dir_all(
        junit
            .parent()
            .context("JUnit report has no parent directory")?,
    )?;
    let graph = WorkspaceGraph::load(root)?;
    let mut filter = package_filter(crates);
    if !job.filter.is_empty() {
        filter = format!("({filter}) and ({})", job.filter);
    }
    let environment = coverage_environment(root)?;
    clean(root, &environment)?;
    let mut listing = nextest_list(root, crates);
    unit_targets(&mut listing, &graph, crates);
    listing.envs(&environment);
    let list: TestList = serde_json::from_slice(&captured(listing, "listing this job's tests")?)?;
    let expected = expected_unit_tests(root, &graph, job, &list)?;
    let programs = fixture_programs(root, &graph, crates, &environment)?;
    let mut command = nextest(root, crates, &filter);
    unit_targets(&mut command, &graph, crates);
    command.envs(&environment);
    if !job.partition.is_empty() {
        command.args(["--partition", &job.partition]);
    }
    test_program_environment(&mut command, &programs);
    if junit.is_file() {
        std::fs::remove_file(&junit)?;
    }
    succeed(command, "running this job's instrumented unit tests")?;
    let required = if job.partition.is_empty() && job.filter.is_empty() {
        crates
            .iter()
            .filter(|krate| {
                let info = &plan.crates[*krate];
                counted.has_tests(&info.prefix()) || !info.integration_targets.is_empty()
            })
            .cloned()
            .collect()
    } else {
        BTreeSet::new()
    };
    let counts = read_unit_times(&junit, plan, crates, &required)?;
    let test_ids = match std::fs::read_to_string(&junit) {
        Ok(text) => unit_test_ids(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        test_ids == expected,
        "executed test IDs differ from the planned job {}",
        job.name
    );
    if let Some(path) = verdict {
        std::fs::write(path, "passed\n")?;
    }
    let total: u64 = counts.values().map(|(tests, _, _)| tests).sum();
    let (files, damaged_profiles) = if total > 0 {
        report(
            root,
            counted,
            scratch.path(),
            &programs.values().cloned().collect::<Vec<_>>(),
            &environment,
        )?
    } else {
        (Files::new(), 0)
    };
    // LLVM has measured the subject as a whole. A source file may belong
    // to several of its test packages' production dependencies. Give each
    // eligible part the shared job evidence; combine takes the set union.
    let mut by_owner: BTreeMap<&str, Files> = BTreeMap::new();
    for (path, coverage) in files {
        let Some(owner) = crate_of(plan, &path) else {
            continue;
        };
        by_owner.entry(owner).or_default().insert(path, coverage);
    }
    for (krate, (tests, seconds, integration)) in counts {
        let mut files = Files::new();
        for (&owner, coverage) in &by_owner {
            if owner == krate.as_str()
                || !plan.crates[owner].test_crate
                    && plan.crates[&krate].test_dependencies.contains(owner)
            {
                files.extend(coverage.clone());
            }
        }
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
            test_ids: Some(test_ids.get(&krate).cloned().unwrap_or_default()),
            damaged_profiles,
            files,
        };
        super::combine::check_part(plan, &part, counted)?;
        write_part(out, &format!("{}-{krate}", job.name), &part)?;
    }
    Ok(())
}

/// The crate that a file belongs to: the one with the longest folder of
/// sources that holds it.
pub fn crate_of<'a>(plan: &'a Plan, path: &str) -> Option<&'a str> {
    plan.crates
        .iter()
        .filter(|(_, info)| path.starts_with(&info.prefix()))
        .max_by_key(|(_, info)| info.dir.len())
        .map(|(name, _)| name.as_str())
}

fn gold(
    root: &Path,
    plan: &Plan,
    job: &Job,
    counted: &Counted,
    out: &Path,
    verdict: Option<&Path>,
) -> Result<()> {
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
    let share: Vec<_> = if job.gold_fixtures.is_empty() {
        fixtures(root, suite, language)?
            .into_iter()
            .skip(shard - 1)
            .step_by(shards)
            .collect()
    } else {
        job.gold_fixtures.clone()
    };
    ensure!(!share.is_empty(), "{} has no fixture", job.name);
    let scratch = tempfile::tempdir().context("creating a folder")?;
    let environment = coverage_environment(root)?;
    clean(root, &environment)?;
    let name = if suite == Suite::Layers {
        "layers"
    } else {
        "diagnostics"
    };
    let mut build = Command::new("cargo");
    build.current_dir(root).envs(&environment).args([
        "test",
        "--locked",
        "-p",
        TESTSUITE,
        "--test",
        name,
        "--no-run",
        "--message-format=json-render-diagnostics",
    ]);
    let built = Built::parse(&captured(
        build,
        "building this job's instrumented gold harness",
    )?)?;
    let runner = built
        .runners
        .get(name)
        .with_context(|| format!("missing gold runner {name}"))?
        .clone();
    let mut command = Command::new(&runner);
    command.current_dir(root).envs(&environment);
    if suite == Suite::Layers {
        for other in ["java", "kotlin"].iter().filter(|other| *other != language) {
            command.args(["--skip", &format!("/{other}/")]);
        }
    } else {
        let list = scratch.path().join("fixtures.txt");
        std::fs::write(&list, share.join("\n") + "\n").context("writing the fixtures")?;
        command.env("VLIE_GOLD_ONLY", &list);
    }
    if !job.edits.is_empty() {
        command.env("VLIE_GOLD_EDITS", &job.edits);
    }
    succeed(command, "running this job’s instrumented gold harness")?;
    if let Some(path) = verdict {
        std::fs::write(path, "passed\n")?;
    }
    let (mut files, damaged_profiles) =
        report(root, counted, scratch.path(), &[runner], &environment)?;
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
        test_ids: None,
        damaged_profiles,
        files,
    };
    super::combine::check_part(plan, &part, counted)?;
    write_part(out, &job.name, &part)
}
