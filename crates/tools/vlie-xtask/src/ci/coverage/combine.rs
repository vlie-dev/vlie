// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Merges the parts of a run into the two reports. A report that can't be
//! made, or that lacks a figure, is an error: a missing figure must not look
//! like a good one.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::measure::{crate_of, read_plan};
use super::model::{Figures, Files, Measured, Part, merge_into};
use super::render;
use super::source::Counted;
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use vlie_xtask_core::workspace::{git, workspace_root};
use vlie_xtask_verify::verify::coverage_plan::{Mode, Plan, Work};

pub const SCHEMA: u32 = 3;

#[derive(Args)]
pub struct CombineArgs {
    /// The plan that `plan` wrote.
    #[arg(long)]
    plan: PathBuf,
    /// The folder with the parts of every job, in any folders below it.
    #[arg(long)]
    parts: PathBuf,
    /// The folder with the reports to compare with, if there are any.
    #[arg(long)]
    baseline: Option<PathBuf>,
    /// The folder for the reports.
    #[arg(long)]
    out: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub commit: String,
    pub tree: String,
    pub mode: Mode,
    pub unit: Unit,
    /// Only a full run measures the gold fixtures.
    pub gold: Option<Gold>,
    /// Tests run from integration-test targets, included in unit coverage.
    pub integration_tests: BTreeMap<String, u64>,
    /// Exact unit-test contributors and unit-only figures by crate.
    #[serde(default)]
    pub comparison_crates: BTreeMap<String, CrateEvidence>,
    /// Exact planned and executed gold fixtures per report division.
    #[serde(default)]
    pub gold_inputs: BTreeMap<String, BTreeSet<String>>,
    /// Measured jobs with rejected raw profiles, counted once per job.
    #[serde(default)]
    pub damaged_profiles: BTreeMap<String, u64>,
}

impl Report {
    /// Fails when a crate of `plan` with code lacks a figure that the report
    /// owes, or a kind or language of fixtures is absent. The merge and a
    /// restore hold a report to this alike.
    pub fn ensure_whole(&self, plan: &Plan, counted: &Counted) -> Result<()> {
        let selected: BTreeSet<&str> = plan
            .jobs
            .iter()
            .flat_map(|job| match &job.work {
                Work::Unit { crates } => crates.as_slice(),
                Work::Gold { .. } => &[],
            })
            .map(String::as_str)
            .collect();
        for (name, info) in &plan.crates {
            let owed = self.mode == Mode::Full || selected.contains(name.as_str());
            if !owed || !counted.has_code(&info.prefix()) {
                continue;
            }
            let unit = if info.test_crate {
                &self.unit.test_crates
            } else {
                &self.unit.crates
            };
            ensure!(
                unit.get(name).is_some_and(|c| c.report.total.is_measured()),
                "{name} has code and no figure"
            );
            if let Some(gold) = self.gold.as_ref().filter(|_| !info.test_crate) {
                let slices = gold.kinds.values().chain(gold.languages.values());
                for slice in std::iter::once(&gold.all).chain(slices) {
                    ensure!(
                        slice
                            .crates
                            .get(name)
                            .is_some_and(|c| c.total.is_measured()),
                        "{name} has code and no figure of the gold fixtures"
                    );
                }
            }
        }
        for job in &plan.jobs {
            if let Work::Gold {
                suite, language, ..
            } = &job.work
            {
                let gold = self.gold.as_ref().context("the gold report is missing")?;
                ensure!(
                    gold.kinds.contains_key(suite.name()) && gold.languages.contains_key(language),
                    "the gold report lacks the {language} {} fixtures",
                    suite.name()
                );
                ensure!(
                    gold.all.total.lines.covered > 0,
                    "the gold fixtures reach nothing"
                );
            }
        }
        Ok(())
    }
}

/// Identity and measurement of the unit tests that could exercise a crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrateEvidence {
    /// Workspace-relative package directory, to detect moved crates.
    pub dir: String,
    /// Every supplier package and its executed test identities. `None` is
    /// unknown, never equal evidence for comparison.
    pub tests: BTreeMap<String, Option<BTreeSet<String>>>,
    /// Unit-only instrumented and source-counted code. Gold-only inventory
    /// isn't comparable with a PR that deliberately measures no gold.
    pub report: CrateReport,
}

/// The figures of one crate, and of each of its modules.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrateReport {
    pub total: Figures,
    pub modules: BTreeMap<String, Figures>,
}

pub type Division = BTreeMap<String, CrateReport>;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Unit {
    /// The sum over the crates of the product.
    pub total: Figures,
    pub crates: BTreeMap<String, UnitCrate>,
    /// The crates with the tools for tests, never in the total.
    pub test_crates: BTreeMap<String, UnitCrate>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct UnitCrate {
    #[serde(flatten)]
    pub report: CrateReport,
    pub tests: u64,
    pub seconds: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Slice {
    pub total: Figures,
    pub crates: Division,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Gold {
    #[serde(flatten)]
    pub all: Slice,
    /// By the kind of fixture.
    pub kinds: BTreeMap<String, Slice>,
    pub languages: BTreeMap<String, Slice>,
    /// The modules of the analysis crates that no fixture reaches.
    pub unreached: Vec<String>,
}

/// The merged files of each report, which the LCOV files and the pages show.
#[derive(Debug, Default)]
pub struct Merged {
    pub unit: Files,
    /// The unit tests of the tool crates, apart from the product.
    pub tools: Files,
    pub gold: Files,
}

fn divide(plan: &Plan, files: &Files) -> Slice {
    let mut slice = Slice::default();
    for (path, coverage) in files {
        let Some(krate) = crate_of(plan, path) else {
            continue;
        };
        let figures = coverage.figures();
        let report = slice.crates.entry(krate.to_owned()).or_default();
        report.total.add(figures);
        report.modules.insert(path.clone(), figures);
        slice.total.add(figures);
    }
    slice
}

/// Whether the crate that `path` belongs to is part of the product.
fn is_product(plan: &Plan, path: &str) -> bool {
    let info = crate_of(plan, path).and_then(|krate| plan.crates.get(krate));
    info.is_some_and(|info| !info.test_crate)
}

/// Gives each report, as not run, the product code that only the builds of
/// the other instrumented, such as a generic function that only another crate
/// instantiates. The unit report takes it for the crates that `measured` takes.
fn share_inventory(plan: &Plan, merged: &mut Merged, measured: impl Fn(&str) -> bool) {
    let mut inventory = Files::new();
    for (path, coverage) in merged.unit.iter().chain(&merged.gold) {
        if is_product(plan, path) {
            let file = inventory.entry(path.clone()).or_default();
            file.merge(&coverage.unreached());
        }
    }
    for (path, coverage) in &inventory {
        merged.gold.entry(path.clone()).or_default().merge(coverage);
        if measured(path) {
            merged.unit.entry(path.clone()).or_default().merge(coverage);
        }
    }
}

/// Refuses a part whose figures can't be what its job measured.
pub fn check_part(plan: &Plan, part: &Part, counted: &Counted) -> Result<()> {
    let job = &part.job;
    let mut total = Figures::default();
    for (path, coverage) in &part.files {
        ensure!(
            coverage.is_consistent(),
            "the part of {job} ran code of {path} that isn't instrumented"
        );
        let owned = match &part.measured {
            Measured::Unit { krate, .. } => crate_of(plan, path).is_some_and(|owner| {
                owner == krate
                    || is_product(plan, path)
                        && plan.crates[krate].test_dependencies.contains(owner)
            }),
            Measured::Gold { .. } => is_product(plan, path),
        };
        ensure!(owned, "the part of {job} has {path}, which isn't its own");
        total.add(coverage.figures());
    }
    match &part.measured {
        Measured::Unit { krate, tests, .. } => {
            let info = plan.crates.get(krate).context("an unknown crate")?;
            ensure!(
                total.is_measured()
                    || part.files.is_empty() && *tests == 0
                    || !counted.has_code(&info.prefix()),
                "{krate} has code and no figure"
            );
            let owes_product = (!info.test_crate && counted.has_code(&info.prefix()))
                || info.test_dependencies.iter().any(|dependency| {
                    plan.crates
                        .get(dependency)
                        .is_some_and(|info| !info.test_crate && counted.has_code(&info.prefix()))
                });
            ensure!(
                *tests == 0
                    || !owes_product
                    || part.files.iter().any(|(path, coverage)| {
                        is_product(plan, path) && !coverage.lines.hit.is_empty()
                    }),
                "{krate} passed tests but has no covered product file"
            );
            ensure!(
                part.test_ids
                    .as_ref()
                    .is_none_or(|ids| ids.len() as u64 == *tests),
                "{krate} has a different number of test identities than executed tests"
            );
        }
        Measured::Gold { fixtures } => ensure!(
            *fixtures > 0
                && total.is_measured()
                && total.lines.covered > 0
                && total.regions.covered > 0
                && total.functions.covered > 0,
            "the part of {job} is empty"
        ),
    }
    Ok(())
}

fn expected_parts(plan: &Plan) -> BTreeSet<(&str, &str)> {
    let mut missing = BTreeSet::new();
    for job in &plan.jobs {
        match &job.work {
            Work::Unit { crates } => {
                let parts = crates
                    .iter()
                    .map(|krate| (job.name.as_str(), krate.as_str()));
                missing.extend(parts);
            }
            Work::Gold { .. } => {
                missing.insert((job.name.as_str(), ""));
            }
        }
    }
    missing
}

fn part_key(part: &Part) -> (&str, &str) {
    let krate = match &part.measured {
        Measured::Unit { krate, .. } => krate.as_str(),
        Measured::Gold { .. } => "",
    };
    (&part.job, krate)
}

/// Merges `parts`, which must hold exactly what `plan` planned.
pub fn merge(plan: &Plan, parts: &[Part], counted: &Counted) -> Result<(Report, Merged)> {
    let mut missing = expected_parts(plan);
    let planned_gold = plan
        .jobs
        .iter()
        .any(|job| matches!(job.work, Work::Gold { .. }));
    if plan.mode == Mode::Full {
        ensure!(
            planned_gold && missing.iter().any(|(_, krate)| !krate.is_empty()),
            "the report would be empty: the plan of a full run lacks a kind of job"
        );
    }

    let mut unit = Unit::default();
    let mut merged = Merged::default();
    let mut unit_crates: BTreeMap<&str, (u64, f64)> = BTreeMap::new();
    let mut integration_tests = BTreeMap::new();
    let mut test_sets: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
    let mut gold_parts = Vec::new();
    let mut damaged_profiles = BTreeMap::new();
    for part in parts {
        ensure!(
            part.commit == plan.commit && part.tree == plan.tree,
            "a part of {} is of another commit",
            part.job
        );
        let (_, krate) = part_key(part);
        ensure!(
            missing.remove(&(part.job.as_str(), krate)),
            "a part of {} {krate} is there twice or wasn't planned",
            part.job
        );
        check_part(plan, part, counted)?;
        let damaged = damaged_profiles
            .entry(part.job.clone())
            .or_insert(part.damaged_profiles);
        ensure!(
            *damaged == part.damaged_profiles,
            "parts of {} disagree about damaged profiles",
            part.job
        );
        match &part.measured {
            Measured::Unit {
                krate,
                tests,
                seconds,
                integration,
            } => {
                let all = test_sets
                    .entry(krate.clone())
                    .or_insert_with(|| Some(BTreeSet::new()));
                if let (Some(all_ids), Some(part_ids)) = (all.as_mut(), part.test_ids.as_ref()) {
                    ensure!(
                        all_ids.is_disjoint(part_ids),
                        "a unit test of {krate} was executed twice"
                    );
                    all_ids.extend(part_ids.iter().cloned());
                } else {
                    *all = None;
                }
                if *integration > 0 {
                    *integration_tests.entry(krate.clone()).or_default() += integration;
                }
                let times = unit_crates.entry(krate).or_default();
                times.0 += tests;
                times.1 += seconds;
                merge_into(&mut merged.unit, &part.files);
            }
            Measured::Gold { .. } => {
                merge_into(&mut merged.gold, &part.files);
                gold_parts.push(part);
            }
        }
    }
    let missing: Vec<_> = missing
        .iter()
        .map(|(job, krate)| format!("{job} {krate}").trim_end().to_owned())
        .collect();
    ensure!(
        missing.is_empty(),
        "parts are missing: {}",
        missing.join(", ")
    );

    // Coverage supplied by a companion crate belongs to the actual product
    // crate. A selected package may also own tests but no production code.
    let owners: BTreeSet<&str> = merged
        .unit
        .keys()
        .filter_map(|path| crate_of(plan, path))
        .collect();
    for owner in owners {
        unit_crates.entry(owner).or_default();
    }
    for (name, info) in &plan.crates {
        let exercised = test_sets
            .keys()
            .any(|supplier| plan.crates[supplier].test_dependencies.contains(name));
        if !info.test_crate && (plan.mode == Mode::Full || exercised) {
            unit_crates.entry(name).or_default();
        }
    }
    let measured =
        |path: &str| crate_of(plan, path).is_some_and(|krate| unit_crates.contains_key(krate));
    let mut unit_only = merged.unit.clone();
    counted.add_uninstrumented(&mut unit_only, measured);
    let mut comparable = divide(plan, &unit_only).crates;
    let mut comparison_crates = BTreeMap::new();
    for &owner in unit_crates.keys() {
        let tests = test_sets
            .iter()
            .filter(|(supplier, _)| {
                supplier.as_str() == owner
                    || plan.crates[supplier.as_str()]
                        .test_dependencies
                        .contains(owner)
            })
            .map(|(supplier, tests)| (supplier.clone(), tests.clone()))
            .collect();
        comparison_crates.insert(
            owner.to_owned(),
            CrateEvidence {
                dir: plan.crates[owner].dir.clone(),
                tests,
                report: comparable.remove(owner).unwrap_or_default(),
            },
        );
    }

    // Both reports are about the same product: the code that either kind of
    // build instrumented, and the functions that only the sources show.
    if planned_gold {
        share_inventory(plan, &mut merged, measured);
        counted.add_uninstrumented(&mut merged.gold, |path| is_product(plan, path));
    }
    counted.add_uninstrumented(&mut merged.unit, measured);

    let mut divided = divide(plan, &merged.unit).crates;
    for (krate, (tests, seconds)) in unit_crates {
        let info = plan.crates.get(krate).context("an unknown crate")?;
        let report = divided.remove(krate).unwrap_or_default();
        let entry = UnitCrate {
            report,
            tests,
            seconds,
        };
        if info.test_crate {
            unit.test_crates.insert(krate.to_owned(), entry);
        } else {
            unit.total.add(entry.report.total);
            unit.crates.insert(krate.to_owned(), entry);
        }
    }

    let gold = planned_gold.then(|| gold_report(plan, &merged.gold, &gold_parts));
    damaged_profiles.retain(|_, count| *count > 0);
    let report = Report {
        schema: SCHEMA,
        commit: plan.commit.clone(),
        tree: plan.tree.clone(),
        mode: plan.mode,
        unit,
        gold,
        integration_tests,
        comparison_crates,
        gold_inputs: gold_inputs(plan, &gold_parts),
        damaged_profiles,
    };
    report.ensure_whole(plan, counted)?;
    let (product, tools) = std::mem::take(&mut merged.unit)
        .into_iter()
        .partition(|(path, _)| is_product(plan, path));
    merged.unit = product;
    merged.tools = tools;
    Ok((report, merged))
}

/// A gold division can compare only when every named fixture ran exactly once.
fn gold_inputs(plan: &Plan, parts: &[&Part]) -> BTreeMap<String, BTreeSet<String>> {
    let mut inputs: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
    for part in parts {
        let Some(job) = plan.jobs.iter().find(|job| job.name == part.job) else {
            continue;
        };
        let Work::Gold {
            suite, language, ..
        } = &job.work
        else {
            continue;
        };
        let Measured::Gold { fixtures } = &part.measured else {
            continue;
        };
        let ids: BTreeSet<_> = job
            .gold_fixtures
            .iter()
            .map(|fixture| format!("{}:{language}:{fixture}", suite.name()))
            .collect();
        let known = ids.len() as u64 == *fixtures && !ids.is_empty();
        for division in [
            "all".to_owned(),
            format!("kind:{}", suite.name()),
            format!("language:{language}"),
        ] {
            let set = inputs
                .entry(division)
                .or_insert_with(|| Some(BTreeSet::new()));
            if let Some(set_ids) = set
                .as_mut()
                .filter(|set_ids| known && set_ids.is_disjoint(&ids))
            {
                set_ids.extend(ids.iter().cloned());
            } else {
                *set = None;
            }
        }
    }
    inputs
        .into_iter()
        .filter_map(|(name, ids)| ids.map(|ids| (name, ids)))
        .collect()
}

/// The gold report of `all` that the parts cover. A share of the parts is
/// measured against the same code as the whole, so its figures compare.
fn gold_report(plan: &Plan, all: &Files, parts: &[&Part]) -> Gold {
    let mut kinds: BTreeMap<&str, Vec<&Part>> = BTreeMap::new();
    let mut languages: BTreeMap<&str, Vec<&Part>> = BTreeMap::new();
    for &part in parts {
        let job = plan.jobs.iter().find(|job| job.name == part.job);
        if let Some(Work::Gold {
            suite, language, ..
        }) = job.map(|job| &job.work)
        {
            kinds.entry(suite.name()).or_default().push(part);
            languages.entry(language).or_default().push(part);
        }
    }
    let slices = |groups: BTreeMap<&str, Vec<&Part>>| {
        groups
            .into_iter()
            .map(|(name, parts)| {
                let mut files: Files = all
                    .iter()
                    .map(|(path, coverage)| (path.clone(), coverage.unreached()))
                    .collect();
                for part in parts {
                    merge_into(&mut files, &part.files);
                }
                (name.to_owned(), divide(plan, &files))
            })
            .collect()
    };
    let unreached = all
        .iter()
        .filter(|(path, coverage)| {
            let info = crate_of(plan, path).and_then(|krate| plan.crates.get(krate));
            info.is_some_and(|info| info.analysis)
                && !coverage.lines.all.is_empty()
                && coverage.lines.hit.is_empty()
        })
        .map(|(path, _)| path.clone())
        .collect();
    Gold {
        all: divide(plan, all),
        kinds: slices(kinds),
        languages: slices(languages),
        unreached,
    }
}

/// Every `.json` file below `folder`, as a part. No download creates the folder
/// when no job uploaded a part, and `merge` then names what is missing.
pub fn read_parts(folder: &Path) -> Result<Vec<Part>> {
    read_parts_with(&OsFiles, folder)
}

/// Reads artifact parts through the same bounded traversal for every filesystem.
pub fn read_parts_with(files: &dyn FileSystem, folder: &Path) -> Result<Vec<Part>> {
    match files.entry_kind(folder) {
        Ok(EntryKind::Directory) => {}
        Ok(_) => anyhow::bail!("{} is not a parts directory", folder.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    }
    let mut parts = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        for path in files
            .children(&folder)
            .with_context(|| format!("listing {}", folder.display()))?
        {
            match files.entry_kind(&path)? {
                EntryKind::Directory => pending.push(path),
                EntryKind::File
                    if path
                        .extension()
                        .is_some_and(|extension| extension == "json") =>
                {
                    let text = files
                        .read_text(&path)
                        .with_context(|| format!("reading {}", path.display()))?;
                    let part = serde_json::from_str(&text)
                        .with_context(|| format!("merging {}", path.display()))?;
                    parts.push(part);
                }
                EntryKind::File => {}
                _ => anyhow::bail!("invalid coverage artifact entry {}", path.display()),
            }
        }
    }
    Ok(parts)
}

/// The report in `folder`, or `None` when there is none to compare with.
pub fn read_report(folder: &Path) -> Result<Option<Report>> {
    read_report_with(&OsFiles, folder)
}

/// Reads a regular report document from the supplied filesystem.
pub fn read_report_with(files: &dyn FileSystem, folder: &Path) -> Result<Option<Report>> {
    let path = folder.join("report.json");
    match files.entry_kind(&path) {
        Ok(EntryKind::File) => {}
        Ok(_) => anyhow::bail!("{} is not a regular report", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let text = match files.read_text(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let report: Report =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok((report.schema == SCHEMA).then_some(report))
}

pub fn run(args: &CombineArgs) -> Result<()> {
    let root = workspace_root()?;
    let plan = read_plan(&args.plan)?;
    super::ensure_checked_out(&plan)?;
    let parts = read_parts(&args.parts);
    let dirs: Vec<_> = plan.crates.values().map(|info| info.dir.as_str()).collect();
    let counted = Counted::read(&root, &dirs)?;
    let (report, merged) = match parts
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error:#}"))
        .and_then(|parts| merge(&plan, parts, &counted))
    {
        Ok(report) => report,
        Err(error) => {
            let mut missing = expected_parts(&plan);
            for part in parts.as_deref().unwrap_or_default() {
                let key = part_key(part);
                if missing.contains(&key)
                    && part.commit == plan.commit
                    && part.tree == plan.tree
                    && check_part(&plan, part, &counted).is_ok()
                {
                    missing.remove(&key);
                }
            }
            let jobs: BTreeSet<_> = missing.into_iter().map(|(job, _)| job).collect();
            let mut summary = format!("## Test coverage\n\nCoverage unavailable. {error:#}\n");
            if !jobs.is_empty() {
                summary.push_str("\nJobs without figures\n\n");
                for job in jobs {
                    summary.push_str("- ");
                    summary.push_str(job);
                    summary.push('\n');
                }
            }
            std::fs::create_dir_all(&args.out)?;
            let previous = args.out.join("report.json");
            if previous.is_file() {
                std::fs::remove_file(previous)?;
            }
            for name in ["brief.md", "summary.md"] {
                std::fs::write(args.out.join(name), &summary)?;
            }
            actions::summary(&summary)?;
            return Err(error);
        }
    };
    // Reports to compare with that can't be read are no reason to have none.
    let baseline = args.baseline.as_deref().and_then(|folder| {
        read_report(folder).unwrap_or_else(|error| {
            writeln!(
                std::io::stdout(),
                "::warning::the reports to compare with: {error:#}"
            )
            .expect("writing task output");
            None
        })
    });
    let changed = if plan.mode == Mode::Changed {
        let diff = git(
            &root,
            [
                "diff",
                "--unified=0",
                "--no-color",
                "--no-ext-diff",
                "HEAD^1",
                "HEAD",
            ],
        )?;
        let mut unit = merged.unit.clone();
        unit.extend(merged.tools.clone());
        Some(render::changed_lines(
            &String::from_utf8_lossy(&diff),
            &unit,
        ))
    } else {
        None
    };
    let (before, changed) = (baseline.as_ref(), changed.as_ref());
    let summary = render::write(&root, &args.out, &report, &merged, before, changed)?;
    super::comparison::publish(&super::comparison::compare(&report, before))?;
    actions::summary(&summary)
}
