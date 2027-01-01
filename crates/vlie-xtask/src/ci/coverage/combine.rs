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
use super::plan::{Mode, Plan, Work};
use super::render;
use super::source::Counted;
use crate::actions;
use crate::workspace::{git, workspace_root};

const SCHEMA: u32 = 1;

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
    /// The integration tests of each crate, which neither report counts.
    pub(super) integration_tests: BTreeMap<String, usize>,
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

/// Merges `parts`, which must hold exactly what `plan` planned.
fn merge(plan: &Plan, parts: &[Part], counted: &Counted) -> Result<(Report, Merged)> {
    let mut missing = BTreeSet::new();
    for job in &plan.jobs {
        match &job.work {
            Work::Unit { crates } => {
                let parts = crates.iter().map(|krate| (job.name.as_str(), krate.as_str()));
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
        match &part.measured {
            Measured::Unit {
                krate,
                tests,
                seconds,
            } => {
                let times = unit_crates.entry(krate).or_default();
                times.0 += tests;
                times.1 += seconds;
                merge_into(&mut merged.unit, &part.files);
            }
            Measured::Gold { fixtures } => {
                ensure!(
                    *fixtures > 0 && !part.files.is_empty(),
                    "the part of {} is empty",
                    part.job
                );
                merge_into(&mut merged.gold, &part.files);
                gold_parts.push(part);
            }
        }
    }
    let missing: Vec<_> = missing
        .iter()
        .map(|(job, krate)| format!("{job} {krate}").trim_end().to_owned())
        .collect();
    ensure!(missing.is_empty(), "parts are missing: {}", missing.join(", "));

    let mut divided = divide(plan, &merged.unit).crates;
    for (krate, (tests, seconds)) in unit_crates {
        let info = plan.crates.get(krate).context("an unknown crate")?;
        let report = divided.remove(krate).unwrap_or_default();
        let prefix = if info.dir.is_empty() {
            "src/".to_owned()
        } else {
            format!("{}/", info.dir)
        };
        ensure!(
            report.total.lines.total > 0 || !counted.has_code(&prefix),
            "{krate} has code and no figure"
        );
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
        integration_tests: plan
            .crates
            .iter()
            .filter(|(_, info)| info.integration_tests > 0)
            .map(|(name, info)| (name.clone(), info.integration_tests))
            .collect(),
    };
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

/// Every `.json` file below `folder`, as a part.
fn read_parts(folder: &Path, parts: &mut Vec<Part>) -> Result<()> {
    let entries =
        std::fs::read_dir(folder).with_context(|| format!("listing {}", folder.display()))?;
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() {
            read_parts(&path, parts)?;
        } else if path.extension().is_some_and(|extension| extension == "json") {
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
    let mut parts = Vec::new();
    // A run without a job to do has downloaded no part.
    if !plan.jobs.is_empty() {
        read_parts(&args.parts, &mut parts)?;
    }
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
        Some(render::changed_lines(&String::from_utf8_lossy(&diff), &merged.unit))
    } else {
        None
    };
    let summary = render::write(&root, &args.out, &report, &merged, baseline.as_ref(), changed.as_ref())?;
    actions::summary(&summary)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::model::FileCoverage;
    use super::super::plan::{CrateInfo, Job, Suite};
    use super::*;

    fn job(name: &str, work: Work) -> Job {
        Job {
            name: name.to_owned(),
            work,
            mise: String::new(),
            sync: String::new(),
            tools: BTreeSet::new(),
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
            integration_tests: 1,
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
            coverage.lines.add(line, hit.contains(&line));
        }
        BTreeMap::from([(path.to_owned(), coverage)])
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
        assert_eq!(report.unit.total.lines.show(), "25.0% (1/4)");
        assert_eq!(report.unit.test_crates["tools"].report.total.lines.covered, 2);
        assert_eq!(report.unit.crates["a"].tests, 2);
        let gold = report.gold.expect("the gold report");
        assert_eq!(gold.all.total.lines.show(), "40.0% (2/5)");
        assert_eq!(gold.kinds["diagnostics"].total.lines.show(), "20.0% (1/5)");
        assert_eq!(gold.languages["kotlin"].total.lines.show(), "40.0% (2/5)");
        let modules = &gold.languages["java"].crates["a"].modules;
        assert_eq!(modules["crates/a/src/lib.rs"].lines.covered, 1);
        assert_eq!(gold.unreached, ["crates/a/src/dead.rs"]);
        assert_eq!(report.integration_tests["a"], 1);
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

    #[test]
    fn a_part_that_cannot_be_read_fails_the_merge() {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(folder.path().join("unit.json"), "{").expect("a file");
        assert!(read_parts(folder.path(), &mut Vec::new()).is_err());
    }
}
