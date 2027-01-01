// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds instrumented test executables once and runs the plan from them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;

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
        Work::Unit { crates } => unit(&root, &plan, job, crates, &counted, &args.archive, &args.out),
        Work::Gold { .. } => gold(&root, &plan, job, &counted, &args.archive, &args.out),
    }
}

#[derive(Args)]
pub struct BuildArgs {
    /// The exact plan for the jobs that will consume this build.
    #[arg(long)]
    plan: PathBuf,
    /// Directory for the instrumented archive and its supporting programs.
    #[arg(long)]
    out: PathBuf,
}

/// One workspace build supplies the binaries of every job. The archive is
/// filtered once for the unit jobs. Gold runs keep their two harness binaries
/// separately, since they share the database inside each harness process.
pub fn build(args: &BuildArgs) -> Result<()> {
    let root = workspace_root()?;
    let plan = read_plan(&args.plan)?;
    super::ensure_checked_out(&plan)?;
    let unit_dir = args.out.join("unit");
    std::fs::create_dir_all(&unit_dir)?;
    let graph = WorkspaceGraph::load(&root)?;
    let mut programs = BTreeMap::new();
    for job in &plan.jobs {
        if let Work::Unit { crates } = &job.work {
            for krate in crates {
                programs.extend(graph.test_programs(krate)?);
            }
        }
    }
    let program_dir = unit_dir.join("programs");
    std::fs::create_dir_all(&program_dir)?;
    for (name, path) in build_test_programs(&root, &programs)? {
        std::fs::copy(path, program_dir.join(name))?;
    }
    let archive = unit_dir.join("tests.tar.zst");
    let mut command = llvm_cov(&root);
    command.args(["nextest-archive", "--locked", "--workspace", "--remap-path-prefix"]);
    command.arg("--archive-file").arg(&archive);
    succeed(command, "archiving the instrumented workspace")?;
    if plan.jobs.iter().any(|job| matches!(job.work, Work::Gold { .. })) {
        let gold_dir = args.out.join("gold");
        std::fs::create_dir_all(&gold_dir)?;
        let metadata = Command::new("tar")
            .args(["-xOf"]).arg(&archive)
            .arg("target/nextest/binaries-metadata.json").output()?;
        ensure!(metadata.status.success(), "reading the gold runner paths");
        let metadata: serde_json::Value = serde_json::from_slice(&metadata.stdout)?;
        let binaries = metadata["rust-binaries"].as_object().context("missing test binaries")?;
        for name in ["diagnostics", "layers"] {
            let id = format!("{TESTSUITE}::{name}");
            let path = binaries.get(&id).and_then(|b| b["binary-path"].as_str())
                .with_context(|| format!("missing gold runner {id}"))?;
            std::fs::copy(path, gold_dir.join(name))?;
        }
    }
    Ok(())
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
    command.args(["nextest", "--no-report", "--profile", PROFILE, "--no-tests=pass",
        "--remap-path-prefix", "--workspace-remap"]);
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
fn report(root: &Path, counted: &Counted, scratch: &Path, archive: Option<&Path>, object: Option<&Path>) -> Result<Files> {
    for (format, file) in [("--json", "export.json"), ("--lcov", "export.lcov")] {
        let mut command = llvm_cov(root);
        command.args(["report", "--locked", "--workspace", "--remap-path-prefix", format, "--output-path"]);
        command.arg(scratch.join(file));
        if let Some(archive) = archive {
            command.arg("--nextest-archive-file").arg(archive);
        }
        if let Some(object) = object {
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
    ensure!(head.has_tag_name("testsuites"), "the test results have no `testsuites`");
    let tests = head.attribute("tests").context("the test results have no `tests`")?.parse()?;
    let seconds = head.attribute("time").context("the test results have no `time`")?.parse()?;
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
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            crates.iter().map(|name| (name.clone(), (0, 0.0, 0))).collect()
        }
        Err(error) => return Err(error).context("reading the test results"),
    };
    for krate in required {
        ensure!(counts.get(krate).is_some_and(|(tests, _, _)| *tests > 0), "no test of {krate} ran");
    }
    Ok(counts)
}

/// Results are grouped by nextest's binary ID (`package::target`), not
/// by the executable file name. Count integration test targets as well: the
/// relocated unit tests live in companion integration-test targets.
pub fn unit_times(junit: &str, plan: &Plan, crates: &[String]) -> Result<BTreeMap<String, (u64, f64, u64)>> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())?;
    let mut results: BTreeMap<String, (u64, f64, u64)> = crates.iter()
        .map(|name| (name.clone(), (0, 0.0, 0))).collect();
    for suite in doc.root_element().children().filter(|n| n.has_tag_name("testsuite")) {
        let id = suite.attribute("name").context("test suite has no name")?;
        let (package, target) = id.split_once("::").unwrap_or((id, ""));
        let entry = results.get_mut(package).with_context(|| format!("unplanned suite {id}"))?;
        let integration = plan.crates[package].integration_targets.iter().any(|name| name == target);
        for case in suite.children().filter(|n| n.has_tag_name("testcase")) {
            if case.children().any(|n| n.has_tag_name("skipped")) { continue; }
            entry.0 += 1;
            entry.1 += case.attribute("time").context("test has no time")?.parse::<f64>()?;
            entry.2 += u64::from(integration);
        }
    }
    Ok(results)
}

fn unit(
    root: &Path,
    plan: &Plan,
    job: &Job,
    crates: &[String],
    counted: &Counted,
    archive: &Path,
    out: &Path,
) -> Result<()> {
    let scratch = tempfile::tempdir().context("creating a folder")?;
    let junit = junit_path(root)?;
    let graph = WorkspaceGraph::load(root)?;
    let filters: Vec<_> = crates.iter().map(|name| format!("package(={name})")).collect();
    let mut filter = format!("({}) and not (package(={TESTSUITE}) and (binary(=diagnostics) or binary(=layers)))", filters.join(" or "));
    if !job.filter.is_empty() { filter = format!("({filter}) and ({})", job.filter); }
    let archive_file = archive.join("tests.tar.zst");
    let mut command = nextest(root, &archive_file, &filter);
    if !job.partition.is_empty() { command.args(["--partition", &job.partition]); }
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
    if junit.is_file() { std::fs::remove_file(&junit)?; }
    succeed(command, "running the archived unit tests")?;
    let required = if job.partition.is_empty() && job.filter.is_empty() {
        crates.iter().filter(|krate| {
            let info = &plan.crates[*krate];
            counted.has_tests(&info.prefix()) || !info.integration_targets.is_empty()
        }).cloned().collect()
    } else {
        BTreeSet::new()
    };
    let counts = read_unit_times(&junit, plan, crates, &required)?;
    let total: u64 = counts.values().map(|(tests, _, _)| tests).sum();
    let files = if total > 0 { report(root, counted, scratch.path(), Some(&archive_file), None)? } else { Files::new() };
    let mut divided: BTreeMap<String, Files> = BTreeMap::new();
    for (path, coverage) in files {
        let Some(owner) = crate_of(plan, &path) else { continue; };
        if plan.crates[owner].test_crate && !crates.iter().any(|name| name == owner) { continue; }
        let recipient = crates.iter().find(|name| name.as_str() == owner)
            .or_else(|| crates.iter().find(|name| plan.crates[*name].test_dependencies.contains(owner)));
        if let Some(recipient) = recipient { divided.entry(recipient.clone()).or_default().insert(path, coverage); }
    }
    for (krate, (tests, seconds, integration)) in counts {
        let part = Part {
            commit: plan.commit.clone(), tree: plan.tree.clone(), job: job.name.clone(),
            measured: Measured::Unit { krate: krate.clone(), tests, seconds, integration },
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

fn gold(root: &Path, plan: &Plan, job: &Job, counted: &Counted, archive: &Path, out: &Path) -> Result<()> {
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
    let runner = archive.join(if suite == Suite::Layers { "layers" } else { "diagnostics" });
    let target = root.join("target/llvm-cov-target");
    std::fs::create_dir_all(&target)?;
    let mut command = Command::new(&runner);
    command.current_dir(root).env("LLVM_PROFILE_FILE", target.join("gold-%p-%m.profraw"));
    if suite == Suite::Layers {
        for other in ["java", "kotlin"].iter().filter(|other| *other != language) {
            command.args(["--skip", &format!("/{other}/")]);
        }
    } else {
        let list = scratch.path().join("fixtures.txt");
        std::fs::write(&list, share.join("\n") + "\n").context("writing the fixtures")?;
        command.env("VLIE_GOLD_ONLY", &list);
    }
    succeed(command, "running the archived gold harness")?;
    let mut files = report(root, counted, scratch.path(), None, Some(&runner))?;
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

