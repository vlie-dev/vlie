// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds instrumented test executables once and runs the plan from them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::export;
use super::model::{Files, Measured, Part};
use super::source::Counted;
use crate::ci::exact_build::Built;
use vlie_xtask_core::{actions, workspace::workspace_root};
use vlie_xtask_verify::verify::TESTSUITE;
use vlie_xtask_verify::verify::coverage_plan::{self, Job, Mode, Plan, Suite, Work, fixtures};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::jobs::TestList;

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
    /// The directory containing the shared instrumented build.
    #[arg(long)]
    archive: PathBuf,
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
            &args.archive,
            &args.out,
            args.verdict.as_deref(),
        ),
        Work::Gold { .. } => gold(
            &root,
            &plan,
            job,
            &counted,
            &args.archive,
            &args.out,
            args.verdict.as_deref(),
        ),
    }
}

#[derive(Args)]
pub struct BuildArgs {
    /// The exact plan for the jobs that will consume this build (written when mode is supplied).
    #[arg(long)]
    plan: PathBuf,
    /// Plan the required test run from the actual archived tests.
    #[arg(long)]
    mode: Option<Mode>,
    /// Precompile the workspace without archiving or running tests.
    #[arg(long)]
    warm_only: bool,
    /// Directory for the instrumented archive and its supporting programs.
    #[arg(long)]
    out: PathBuf,
}

/// Build the instrumented workspace once, then archive only the executables
/// each planned job reads. The archive commands use the same Cargo inputs,
/// so Cargo reuses the already compiled workspace rather than rebuilding it.
pub fn build(args: &BuildArgs) -> Result<()> {
    let root = workspace_root()?;
    std::fs::create_dir_all(&args.out)?;
    let graph = WorkspaceGraph::load(&root)?;
    let environment = coverage_environment(&root)?;
    let cargo = || {
        let mut command = Command::new("cargo");
        command.current_dir(&root).envs(&environment);
        command
    };
    let mut command = cargo();
    command.args([
        "test",
        "--locked",
        "--workspace",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ]);
    let output = captured(command, "building the instrumented workspace")?;
    if args.warm_only {
        return Ok(());
    }
    let mut built = Built::parse(&output)?;
    let mut list_command = cargo();
    list_command.args([
        "nextest",
        "list",
        "--locked",
        "--workspace",
        "--message-format",
        "json",
    ]);
    let list: TestList =
        serde_json::from_slice(&captured(list_command, "listing the exact tests")?)?;
    let mut plan = match args.mode {
        Some(mode) => coverage_plan::from_test_list(&root, mode, &list)?,
        None => read_plan(&args.plan)?,
    };
    super::ensure_checked_out(&plan)?;
    let mut programs = BTreeMap::new();
    for job in &plan.jobs {
        if let Work::Unit { crates } = &job.work {
            for krate in crates {
                programs.extend(graph.test_programs(krate)?);
            }
        }
    }
    let packages: BTreeSet<_> = programs
        .iter()
        .filter(|(name, _)| !built.programs.contains_key(**name))
        .map(|(_, package)| *package)
        .collect();
    if !packages.is_empty() {
        let mut command = cargo();
        command.args([
            "build",
            "--locked",
            "--bins",
            "--message-format=json-render-diagnostics",
        ]);
        for package in packages {
            command.args(["-p", package]);
        }
        built.extend(Built::parse(&captured(
            command,
            "building the instrumented fixture programs",
        )?)?);
    }
    let mut archived = BTreeSet::new();
    for (index, job) in plan.jobs.iter_mut().enumerate() {
        if job.archive.is_empty() {
            job.archive = if matches!(job.work, Work::Unit { .. }) {
                format!("coverage-unit-{index}")
            } else {
                "coverage-gold-build".to_owned()
            };
        }
        if let Work::Unit { crates } = &job.work {
            if !archived.insert(job.archive.clone()) {
                continue;
            }
            let scratch = tempfile::tempdir()?;
            let archive = scratch.path().join("tests.tar.zst");
            let filter = package_filter(crates);
            let mut command = cargo();
            command
                .args([
                    "nextest",
                    "archive",
                    "--locked",
                    "--workspace",
                    "--filterset",
                    &filter,
                    "--archive-file",
                ])
                .arg(&archive);
            succeed(command, "archiving the already-built job tests")?;
            let directory = scratch.path().join("programs");
            std::fs::create_dir_all(&directory)?;
            let mut names = BTreeSet::new();
            for krate in crates {
                names.extend(graph.test_programs(krate)?.into_keys());
            }
            for name in names {
                let path = built
                    .programs
                    .get(name)
                    .with_context(|| format!("missing instrumented program {name}"))?;
                std::fs::copy(path, directory.join(name))?;
            }
            pack(
                scratch.path(),
                &args.out.join(format!("{}.tar.zst", job.archive)),
            )?;
        }
    }
    if plan
        .jobs
        .iter()
        .any(|job| matches!(job.work, Work::Gold { .. }))
    {
        let scratch = tempfile::tempdir()?;
        for name in ["diagnostics", "layers"] {
            let path = built
                .runners
                .get(name)
                .with_context(|| format!("missing gold runner {name}"))?;
            std::fs::copy(path, scratch.path().join(name))?;
        }
        pack(
            scratch.path(),
            &args.out.join("coverage-gold-build.tar.zst"),
        )?;
    }
    std::fs::write(&args.plan, serde_json::to_string_pretty(&plan)?)?;
    let matrix: Vec<_> = plan
        .jobs
        .iter()
        .enumerate()
        .map(|(index, job)| {
            serde_json::json!({
                "name": job.name, "archive": job.archive, "part": format!("coverage-part-{index}"),
                "mise": job.mise, "sync": job.sync, "tools": job.tools,
            })
        })
        .collect();
    actions::output("jobs", &serde_json::to_string(&matrix)?)?;
    actions::output("tree", &plan.tree)?;
    Ok(())
}

/// The flags and target directory cargo-llvm-cov uses, also for fixture
/// programs built with ordinary Cargo commands.
fn coverage_environment(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut command = Command::new("bash");
    command.args(["-c", "set -euo pipefail; coverage_env=$(cargo llvm-cov show-env --sh --remap-path-prefix); eval \"$coverage_env\"; env -0"]).current_dir(root);
    let bytes = captured(command, "reading the instrumented build environment")?;
    let text = String::from_utf8(bytes)?;
    Ok(text
        .split('\0')
        .filter_map(|entry| {
            entry
                .split_once('=')
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
        })
        .collect())
}

fn captured(mut command: Command, what: &str) -> Result<Vec<u8>> {
    let output = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {what}"))?;
    ensure!(output.status.success(), "{what} failed");
    Ok(output.stdout)
}

fn pack(directory: &Path, output: &Path) -> Result<()> {
    let mut command = Command::new("tar");
    command
        .args(["--zstd", "-cf"])
        .arg(output)
        .arg("-C")
        .arg(directory)
        .arg(".");
    succeed(command, "packing the job executables")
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

/// Run the selected tests using the instrumented archive and the same source
/// checkout. The archive fixes the features and binaries of the shared build.
pub fn nextest(root: &Path, archive: &Path, filter: &str) -> Command {
    let mut command = llvm_cov(root);
    command.args([
        "nextest",
        "--no-report",
        "--profile",
        PROFILE,
        "--no-tests=fail",
        "--remap-path-prefix",
        "--workspace-remap",
    ]);
    command.arg(root).arg("--archive-file").arg(archive);
    command.args(["--filterset", filter]);
    command.env("LLVM_PROFILE_FILE_NAME", "unit-%p-%m.profraw");
    command.env("VLIE_TEST_EXACT_ARCHIVE", "1");
    command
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
fn clean(root: &Path) -> Result<()> {
    let mut command = llvm_cov(root);
    command.args(["clean", "--profraw-only"]);
    succeed(command, "cargo llvm-cov clean")
}

/// The counted files of the packages, as the last runs covered them.
fn report(
    root: &Path,
    counted: &Counted,
    scratch: &Path,
    archive: Option<&Path>,
    objects: &[PathBuf],
) -> Result<Files> {
    for (format, file) in [("--json", "export.json"), ("--lcov", "export.lcov")] {
        let mut command = llvm_cov(root);
        command.args([
            "report",
            "--locked",
            "--workspace",
            "--remap-path-prefix",
            "--no-default-ignore-filename-regex",
            format,
            "--output-path",
        ]);
        command.arg(scratch.join(file));
        if let Some(archive) = archive {
            command.arg("--nextest-archive-file").arg(archive);
        }
        for object in objects {
            command.arg("--object").arg(object);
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

/// Reads a shared archive's results and requires at least one test from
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
    archive: &Path,
    out: &Path,
    verdict: Option<&Path>,
) -> Result<()> {
    let Work::Unit { crates } = &job.work else {
        anyhow::bail!("{} is no unit job", job.name);
    };
    let scratch = tempfile::tempdir().context("creating a folder")?;
    let junit = junit_path(root)?;
    let graph = WorkspaceGraph::load(root)?;
    let mut filter = package_filter(crates);
    if !job.filter.is_empty() {
        filter = format!("({filter}) and ({})", job.filter);
    }
    let archive_file = archive.join("tests.tar.zst");
    let mut command = nextest(root, &archive_file, &filter);
    if !job.partition.is_empty() {
        command.args(["--partition", &job.partition]);
    }
    let mut programs = BTreeMap::new();
    for krate in crates {
        for (name, _) in graph.test_programs(krate)? {
            let path = archive.join("programs").join(name);
            ensure!(path.is_file(), "the shared build has no {name}");
            programs.insert(name.to_owned(), path);
        }
    }
    test_program_environment(&mut command, &programs);
    clean(root)?;
    if junit.is_file() {
        std::fs::remove_file(&junit)?;
    }
    succeed(command, "running the archived unit tests")?;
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
        test_ids == job.test_ids,
        "executed test IDs differ from the planned job {}",
        job.name
    );
    if let Some(path) = verdict {
        std::fs::write(path, "passed\n")?;
    }
    let total: u64 = counts.values().map(|(tests, _, _)| tests).sum();
    let files = if total > 0 {
        report(
            root,
            counted,
            scratch.path(),
            Some(&archive_file),
            &programs.values().cloned().collect::<Vec<_>>(),
        )?
    } else {
        Files::new()
    };
    let mut divided: BTreeMap<String, Files> = BTreeMap::new();
    for (path, coverage) in files {
        let Some(owner) = crate_of(plan, &path) else {
            continue;
        };
        if plan.crates[owner].test_crate && !crates.iter().any(|name| name == owner) {
            continue;
        }
        let recipient = crates
            .iter()
            .find(|name| name.as_str() == owner)
            .or_else(|| {
                crates
                    .iter()
                    .find(|name| plan.crates[*name].test_dependencies.contains(owner))
            });
        if let Some(recipient) = recipient {
            divided
                .entry(recipient.clone())
                .or_default()
                .insert(path, coverage);
        }
    }
    for (krate, (tests, seconds, integration)) in counts {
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
            files: divided.remove(&krate).unwrap_or_default(),
        };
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
    archive: &Path,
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
    clean(root)?;
    let runner = archive.join(if suite == Suite::Layers {
        "layers"
    } else {
        "diagnostics"
    });
    let target = root.join("target/llvm-cov-target");
    std::fs::create_dir_all(&target)?;
    let mut command = Command::new(&runner);
    command
        .current_dir(root)
        .env("LLVM_PROFILE_FILE", target.join("gold-%p-%m.profraw"));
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
    succeed(command, "running the archived gold harness")?;
    if let Some(path) = verdict {
        std::fs::write(path, "passed\n")?;
    }
    let mut files = report(root, counted, scratch.path(), None, &[runner])?;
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
        files,
    };
    write_part(out, &job.name, &part)
}
