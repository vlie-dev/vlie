// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Merges the parts of a run into the two reports. A report that can't be
//! made, or that lacks a figure, is an error: a missing figure must not look
//! like a good one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::measure::{crate_of, read_plan};
use super::model::{Figures, Files, Measured, Part, merge_into};
use super::render;
use super::source::Counted;
use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::{git, workspace_root};
use vlie_xtask_verify::verify::coverage_plan::{Mode, Plan, Work};

const SCHEMA: u32 = 2;

#[derive(Args)]
pub(super) struct CombineArgs {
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
pub(super) struct Report {
    pub(super) schema: u32,
    pub(super) commit: String,
    pub(super) tree: String,
    pub(super) mode: Mode,
    pub(super) unit: Unit,
    /// Only a full run measures the gold fixtures.
    pub(super) gold: Option<Gold>,
    /// Tests run from integration-test targets, included in unit coverage.
    pub(super) integration_tests: BTreeMap<String, u64>,
}

impl Report {
    /// Fails when a crate of `plan` with code lacks a figure that the report
    /// owes, or a kind or language of fixtures is absent. The merge and a
    /// restore hold a report to this alike.
    pub(super) fn ensure_whole(&self, plan: &Plan, counted: &Counted) -> Result<()> {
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

/// The figures of one crate, and of each of its modules.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct CrateReport {
    pub(super) total: Figures,
    pub(super) modules: BTreeMap<String, Figures>,
}

pub(super) type Division = BTreeMap<String, CrateReport>;

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Unit {
    /// The sum over the crates of the product.
    pub(super) total: Figures,
    pub(super) crates: BTreeMap<String, UnitCrate>,
    /// The crates with the tools for tests, never in the total.
    pub(super) test_crates: BTreeMap<String, UnitCrate>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct UnitCrate {
    #[serde(flatten)]
    pub(super) report: CrateReport,
    pub(super) tests: u64,
    pub(super) seconds: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Slice {
    pub(super) total: Figures,
    pub(super) crates: Division,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Gold {
    #[serde(flatten)]
    pub(super) all: Slice,
    /// By the kind of fixture.
    pub(super) kinds: BTreeMap<String, Slice>,
    pub(super) languages: BTreeMap<String, Slice>,
    /// The modules of the analysis crates that no fixture reaches.
    pub(super) unreached: Vec<String>,
}

/// The merged files of each report, which the LCOV files and the pages show.
#[derive(Debug, Default)]
pub(super) struct Merged {
    pub(super) unit: Files,
    /// The unit tests of the tool crates, apart from the product.
    pub(super) tools: Files,
    pub(super) gold: Files,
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
fn check_part(plan: &Plan, part: &Part, counted: &Counted) -> Result<()> {
    let job = &part.job;
    let mut total = Figures::default();
    for (path, coverage) in &part.files {
        ensure!(
            coverage.is_consistent(),
            "the part of {job} ran code of {path} that isn't instrumented"
        );
        let owned = match &part.measured {
            Measured::Unit { krate, .. } => crate_of(plan, path).is_some_and(|owner| {
                owner == krate || is_product(plan, path) && plan.crates[krate].test_dependencies.contains(owner)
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
                total.is_measured() || part.files.is_empty() && *tests == 0 || !counted.has_code(&info.prefix()),
                "{krate} has code and no figure"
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

/// Merges `parts`, which must hold exactly what `plan` planned.
fn merge(plan: &Plan, parts: &[Part], counted: &Counted) -> Result<(Report, Merged)> {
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
    let mut gold_parts = Vec::new();
    for part in parts {
        ensure!(
            part.commit == plan.commit && part.tree == plan.tree,
            "a part of {} is of another commit",
            part.job
        );
        let krate = match &part.measured {
            Measured::Unit { krate, .. } => krate.as_str(),
            Measured::Gold { .. } => "",
        };
        ensure!(
            missing.remove(&(part.job.as_str(), krate)),
            "a part of {} {krate} is there twice or wasn't planned",
            part.job
        );
        check_part(plan, part, counted)?;
        match &part.measured {
            Measured::Unit {
                krate,
                tests,
                seconds,
                integration,
            } => {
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

    let measured =
        |path: &str| crate_of(plan, path).is_some_and(|krate| unit_crates.contains_key(krate));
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
    let report = Report {
        schema: SCHEMA,
        commit: plan.commit.clone(),
        tree: plan.tree.clone(),
        mode: plan.mode,
        unit,
        gold,
        integration_tests,
    };
    report.ensure_whole(plan, counted)?;
    let (product, tools) = std::mem::take(&mut merged.unit)
        .into_iter()
        .partition(|(path, _)| is_product(plan, path));
    merged.unit = product;
    merged.tools = tools;
    Ok((report, merged))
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
fn read_parts(folder: &Path) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    if folder.try_exists()? {
        add_parts(folder, &mut parts)?;
    }
    Ok(parts)
}

fn add_parts(folder: &Path, parts: &mut Vec<Part>) -> Result<()> {
    let entries =
        std::fs::read_dir(folder).with_context(|| format!("listing {}", folder.display()))?;
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() {
            add_parts(&path, parts)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let part = serde_json::from_str(&text)
                .with_context(|| format!("merging {}", path.display()))?;
            parts.push(part);
        }
    }
    Ok(())
}

/// The report in `folder`, or `None` when there is none to compare with.
pub(super) fn read_report(folder: &Path) -> Result<Option<Report>> {
    let path = folder.join("report.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let report: Report =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok((report.schema == SCHEMA).then_some(report))
}

pub(super) fn run(args: &CombineArgs) -> Result<()> {
    let root = workspace_root()?;
    let plan = read_plan(&args.plan)?;
    super::ensure_checked_out(&plan)?;
    let parts = read_parts(&args.parts)?;
    let dirs: Vec<_> = plan.crates.values().map(|info| info.dir.as_str()).collect();
    let counted = Counted::read(&root, &dirs)?;
    let (report, merged) = merge(&plan, &parts, &counted)?;
    // Reports to compare with that can't be read are no reason to have none.
    let baseline = args.baseline.as_deref().and_then(|folder| {
        read_report(folder).unwrap_or_else(|error| {
            println!("::warning::the reports to compare with: {error:#}");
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
    actions::summary(&summary)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::model::FileCoverage;
    use super::*;
    use vlie_xtask_verify::verify::coverage_plan::{CrateInfo, Job, Suite};

    fn job(name: &str, work: Work) -> Job {
        Job {
            name: name.to_owned(),
            work,
            mise: String::new(),
            sync: String::new(),
            tools: BTreeSet::new(),
            filter: String::new(),
            partition: String::new(),
            save_cache: false,
        }
    }

    fn gold_job(suite: Suite, language: &str) -> Job {
        let work = Work::Gold {
            suite,
            language: language.to_owned(),
            shard: 1,
            shards: 1,
        };
        job(&format!("{}-{language}", suite.name()), work)
    }

    pub(in super::super) fn plan() -> Plan {
        let info = |dir: &str, test_crate, analysis| CrateInfo {
            dir: dir.to_owned(),
            test_crate,
            analysis,
            integration_targets: vec!["it".to_owned()],
            test_dependencies: BTreeSet::new(),
        };
        let crates = ["a", "tools"].map(str::to_owned).to_vec();
        Plan {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            jobs: vec![
                job("unit", Work::Unit { crates }),
                gold_job(Suite::Diagnostics, "java"),
                gold_job(Suite::Layers, "kotlin"),
            ],
            crates: BTreeMap::from([
                ("a".to_owned(), info("crates/a", false, true)),
                ("tools".to_owned(), info("crates/tools", true, false)),
            ]),
        }
    }

    fn files(path: &str, lines: &[u32], hit: &[u32]) -> Files {
        let mut coverage = FileCoverage::default();
        for &line in lines {
            let ran = hit.contains(&line);
            coverage.lines.add(line, ran);
            coverage.regions.add([line, 1, line, 9], ran);
            coverage.functions.add([line, 1], ran);
        }
        BTreeMap::from([(path.to_owned(), coverage)])
    }

    /// No download creates the folder when every job failed to upload.
    #[test]
    fn a_run_without_any_part_names_the_jobs_that_left_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let parts = read_parts(&folder.path().join("parts")).expect("no part");
        let error = merge(&plan(), &parts, &Counted::default()).expect_err("no part");
        assert_eq!(
            error.to_string(),
            "parts are missing: diagnostics-java, layers-kotlin, unit a, unit tools"
        );
    }

    fn part(job: &str, measured: Measured, files: Files) -> Part {
        Part {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            job: job.to_owned(),
            measured,
            files,
        }
    }

    fn unit(krate: &str, files: Files) -> Part {
        let measured = Measured::Unit {
            krate: krate.to_owned(),
            tests: 2,
            seconds: 0.5,
            integration: 3,
        };
        part("unit", measured, files)
    }

    fn gold(job: &str, files: Files) -> Part {
        part(job, Measured::Gold { fixtures: 3 }, files)
    }

    pub(in super::super) fn parts() -> Vec<Part> {
        let module = "crates/a/src/lib.rs";
        let mut java = files(module, &[1, 2, 3, 4], &[3]);
        java.extend(files("crates/a/src/dead.rs", &[1], &[]));
        vec![
            unit("a", files(module, &[1, 2, 3, 4], &[1])),
            unit("tools", files("crates/tools/src/lib.rs", &[1, 2], &[1, 2])),
            gold("diagnostics-java", java),
            gold("layers-kotlin", files(module, &[1, 2, 3, 4], &[3, 4])),
        ]
    }

    fn merged(parts: &[Part]) -> Result<Report> {
        merge(&plan(), parts, &Counted::default()).map(|(report, _)| report)
    }

    #[test]
    fn gold_never_counts_for_unit_tests_and_tools_never_for_the_product() {
        let report = merged(&parts()).expect("a report");
        // The module that only a gold build has is in both reports.
        assert_eq!(report.unit.total.lines.show(), "20.0% (1/5)");
        assert_eq!(
            report.unit.test_crates["tools"].report.total.lines.covered,
            2
        );
        assert_eq!(report.unit.crates["a"].tests, 2);
        let gold = report.gold.expect("the gold report");
        assert_eq!(gold.all.total.lines.show(), "40.0% (2/5)");
        assert_eq!(gold.kinds["diagnostics"].total.lines.show(), "20.0% (1/5)");
        assert_eq!(gold.languages["kotlin"].total.lines.show(), "40.0% (2/5)");
        let modules = &gold.languages["java"].crates["a"].modules;
        assert_eq!(modules["crates/a/src/lib.rs"].lines.covered, 1);
        assert_eq!(gold.unreached, ["crates/a/src/dead.rs"]);
        let dead = &report.unit.crates["a"].report.modules["crates/a/src/dead.rs"];
        assert_eq!(dead.lines.show(), "0.0% (0/1)");
        let totals = |f: Figures| [f.lines.total, f.regions.total, f.functions.total];
        assert_eq!(totals(report.unit.total), totals(gold.all.total));
        assert!(!gold.all.crates.contains_key("tools"));
        assert_eq!(report.integration_tests["a"], 3);
    }

    #[test]
    fn a_missing_a_doubled_and_a_foreign_part_fail_the_merge() {
        for left_out in 0..parts().len() {
            let mut some = parts();
            some.remove(left_out);
            let error = merged(&some).expect_err("a missing part");
            assert!(error.to_string().contains("missing"), "{error}");
        }
        let mut doubled = parts();
        doubled.extend(parts().drain(..1));
        assert!(merged(&doubled).is_err());
        let mut foreign = parts();
        foreign[0].tree = "other".to_owned();
        assert!(merged(&foreign).is_err());
    }

    #[test]
    fn an_empty_part_and_an_empty_plan_fail() {
        let mut empty = parts();
        empty[2].files.clear();
        assert!(merged(&empty).is_err());
        let mut plan = plan();
        plan.jobs.clear();
        assert!(merge(&plan, &[], &Counted::default()).is_err());
        plan.mode = Mode::Changed;
        let (report, _) = merge(&plan, &[], &Counted::default()).expect("nothing changed");
        assert!(report.gold.is_none());
    }

    #[test]
    fn a_crate_with_code_and_without_a_figure_fails() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        for (path, text) in [
            (".config/coverage.toml", "exclude = []\n"),
            ("crates/a/src/lib.rs", "fn product() {}\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        }
        let counted = Counted::read(root, &["crates/a"]).expect("the sources");
        let mut parts = parts();
        parts[0].files.clear();
        let error = merge(&plan(), &parts, &counted).expect_err("no figure");
        assert!(error.to_string().contains("no figure"), "{error}");
    }

    fn checkout(files: &[(&str, &str)]) -> (tempfile::TempDir, Counted) {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        let list = [(".config/coverage.toml", "exclude = []\n")];
        for (path, text) in list.iter().chain(files) {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        }
        let counted = Counted::read(root, &["crates/a", "crates/b"]).expect("the sources");
        (checkout, counted)
    }

    /// A crate and an analysis module that no gold binary has, and a module
    /// that no build instrumented, are counted as not reached.
    #[test]
    fn code_that_an_export_lacks_is_counted_as_not_reached() {
        let (_checkout, counted) = checkout(&[
            ("crates/a/src/lib.rs", "mod forgotten;\n"),
            ("crates/a/src/forgotten.rs", "fn lost() {\n}\n"),
            ("crates/b/src/lib.rs", "fn b() {}\n"),
        ]);
        let mut plan = plan();
        let info = CrateInfo {
            dir: "crates/b".to_owned(),
            ..CrateInfo::default()
        };
        plan.crates.insert("b".to_owned(), info);
        plan.jobs[0] = job(
            "unit",
            Work::Unit {
                crates: ["a", "b", "tools"].map(str::to_owned).to_vec(),
            },
        );
        let mut parts = parts();
        parts.push(unit("b", files("crates/b/src/lib.rs", &[1], &[1])));
        let (report, merged) = merge(&plan, &parts, &counted).expect("a report");
        let gold = report.gold.expect("gold");
        assert_eq!(gold.all.crates["b"].total.lines.show(), "0.0% (0/1)");
        assert_eq!(gold.kinds["layers"].crates["b"].total.lines.total, 1);
        assert!(
            gold.unreached
                .contains(&"crates/a/src/forgotten.rs".to_owned())
        );
        assert_eq!(
            report.unit.crates["a"].report.total.lines.show(),
            "14.2% (1/7)"
        );
        let product = report.unit.total;
        assert_eq!(product.lines.total, gold.all.total.lines.total);
        assert_eq!(product.regions.total, gold.all.total.regions.total);
        assert_eq!(product.functions.total, gold.all.total.functions.total);
        assert!(!merged.unit.contains_key("crates/tools/src/lib.rs"));
        assert!(merged.tools.contains_key("crates/tools/src/lib.rs"));
    }

    #[test]
    fn a_part_with_empty_or_impossible_figures_fails() {
        let (_checkout, counted) = checkout(&[("crates/a/src/lib.rs", "fn a() {}\n")]);
        let fails = |change: &dyn Fn(&mut Vec<Part>)| {
            let mut parts = parts();
            change(&mut parts);
            merge(&plan(), &parts, &counted).expect_err("a broken part");
        };
        let module = "crates/a/src/lib.rs";
        // Files without a single figure.
        let hollow = Files::from([(module.to_owned(), FileCoverage::default())]);
        fails(&|parts| parts[2].files = hollow.clone());
        fails(&|parts| parts[0].files = hollow.clone());
        // Lines alone.
        fails(&|parts| {
            let coverage = parts[0].files.get_mut(module).expect("a file");
            coverage.regions = Default::default();
        });
        fails(&|parts| {
            let coverage = parts[2].files.get_mut(module).expect("a file");
            coverage.functions = Default::default();
        });
        // Something ran that isn't instrumented.
        fails(&|parts| {
            let coverage = parts[0].files.get_mut(module).expect("a file");
            coverage.lines.hit.insert(99);
        });
        // A file of another crate.
        fails(&|parts| parts[1].files = files(module, &[1], &[1]));

        // The crate at the root owns its sources, not every other path.
        let mut plan = plan();
        let root = CrateInfo::default();
        plan.crates.insert("root".to_owned(), root);
        plan.jobs[0] = job(
            "unit",
            Work::Unit {
                crates: ["a", "root", "tools"].map(str::to_owned).to_vec(),
            },
        );
        let owned = |path: &str| {
            let mut parts = parts();
            parts.push(unit("root", files(path, &[1], &[1])));
            merge(&plan, &parts, &counted).map(|_| ())
        };
        owned("src/lib.rs").expect("its own source");
        for foreign in ["other/file.rs", "fuzz/src/lib.rs", "tests/it/foo.rs"] {
            assert!(owned(foreign).is_err(), "{foreign}");
            let mut parts = parts();
            parts.push(unit("root", Files::new()));
            parts[2].files.extend(files(foreign, &[1], &[1]));
            assert!(merge(&plan, &parts, &counted).is_err(), "gold: {foreign}");
        }
    }

    #[test]
    fn a_part_that_cannot_be_read_fails_the_merge() {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(folder.path().join("unit.json"), "{").expect("a file");
        assert!(read_parts(folder.path()).is_err());
    }
}
