// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Takes the reports of an earlier run, as the debug build is taken: the queue
//! measures the commit that lands on `main`, and `main` uses its reports.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::combine::{Report, read_report};
use super::plan::{self, Mode, Plan};
use super::render;
use super::source::Counted;
use crate::actions;
use crate::ci::exact_build::{Current, is_fresh, newest_of};
use crate::github::GitHub;
use crate::verify::graph::WorkspaceGraph;
use crate::workspace::{git, workspace_root};

/// How long the reports of a commit are kept.
const OLDEST: SignedDuration = SignedDuration::from_hours(14 * 24);
/// The reports of `main` stay longer: a quiet month must not lose them.
const OLDEST_BASELINE: SignedDuration = SignedDuration::from_hours(90 * 24);

#[derive(Args)]
pub(super) struct FindArgs {
    #[command(flatten)]
    current: Current,
}

#[derive(Args)]
pub(super) struct RestoreArgs {
    /// The folder with the downloaded reports.
    #[arg(long)]
    directory: PathBuf,
}

#[derive(Args)]
pub(super) struct BaselineArgs {
    /// The artifact of the reports to compare with.
    #[arg(long)]
    artifact: String,
    /// The events whose runs on `main` upload it.
    #[arg(long = "event", required = true)]
    events: Vec<String>,
    /// This run, which is no baseline of itself.
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    /// The id of this repository.
    #[arg(long, env = "GITHUB_REPOSITORY_ID")]
    repository: u64,
}

/// Sets the output `name` of the artifact with the reports of this content,
/// and `run` when an earlier run that this one trusts has it.
pub(super) fn find(args: &FindArgs) -> Result<()> {
    let (_, tree) = super::checked_out()?;
    let name = format!("coverage-group-{tree}");
    actions::output("name", &name)?;
    let github = GitHub::from_env()?;
    let found = list(&github, &name).and_then(|artifacts| {
        newest_of(artifacts, &name, Timestamp::now(), OLDEST, |id| {
            args.current
                .accepts(id, || github.get(&format!("actions/runs/{id}")))
        })
    });
    match found {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => println!("no run has measured this commit"),
        // The run then measures itself, which is slower and no less right.
        Err(error) => println!("::warning::earlier reports are unknown: {error:#}"),
    }
    Ok(())
}

fn list(github: &GitHub, name: &str) -> Result<Vec<Value>> {
    let endpoint = format!("actions/artifacts?name={name}&per_page=100");
    github.list(&endpoint, Some("artifacts"))
}

/// Refuses the reports in `directory` unless they are whole for the content
/// of `plan`: both reports of every crate with code, and every file.
fn ensure_restorable(directory: &Path, plan: &Plan, counted: &Counted) -> Result<()> {
    let report = read_report(directory)?.context("there is no report")?;
    ensure!(report.tree == plan.tree, "the report is of other content");
    ensure!(
        report.mode == Mode::Full && report.gold.is_some(),
        "the report is of a part"
    );
    report.ensure_whole(plan, counted)?;
    ensure_files(directory, &report)
}

fn ensure_files(directory: &Path, report: &Report) -> Result<()> {
    let read = |name: &str| {
        let text = std::fs::read_to_string(directory.join(name))
            .with_context(|| format!("reading {name}"))?;
        ensure!(!text.is_empty(), "{name} is empty");
        Ok(text)
    };
    for name in [
        "brief.md",
        "summary.md",
        "html/unit/index.html",
        "html/tools/index.html",
        "html/gold/index.html",
    ] {
        read(name)?;
    }
    let gold = report.gold.as_ref().context("the gold report is missing")?;
    let unit = |crates: &std::collections::BTreeMap<String, super::combine::UnitCrate>| {
        let modules = crates
            .values()
            .flat_map(|krate| krate.report.modules.keys());
        modules.cloned().collect::<BTreeSet<_>>()
    };
    let modules = gold
        .all
        .crates
        .values()
        .flat_map(|krate| krate.modules.keys());
    for (name, modules) in [
        ("unit.lcov", unit(&report.unit.crates)),
        ("tools.lcov", unit(&report.unit.test_crates)),
        ("gold.lcov", modules.cloned().collect()),
    ] {
        if modules.is_empty() {
            continue;
        }
        let text = read(name)?;
        let listed: BTreeSet<_> = text
            .lines()
            .filter_map(|line| line.strip_prefix("SF:"))
            .collect();
        ensure!(
            modules
                .iter()
                .all(|module| listed.contains(module.as_str())),
            "{name} lacks modules of the report"
        );
    }
    Ok(())
}

/// The plan and the sources that a whole report of the checkout answers to.
fn expected() -> Result<(Plan, Counted)> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?;
    let plan = plan::make(&root, &graph, None, super::checked_out()?)?;
    let dirs: Vec<_> = plan.crates.values().map(|info| info.dir.as_str()).collect();
    let counted = Counted::read(&root, &dirs)?;
    Ok((plan, counted))
}

pub(super) fn restore(args: &RestoreArgs) -> Result<()> {
    let (plan, counted) = expected()?;
    let restored = ensure_restorable(&args.directory, &plan, &counted)
        .and_then(|()| render::page(&args.directory));
    match &restored {
        // The job that would have written the summary is skipped.
        Ok(summary) => actions::summary(summary)?,
        Err(error) => println!("::warning::the earlier reports aren't taken: {error:#}"),
    }
    actions::output("hit", &restored.is_ok().to_string())
}

/// Whether the run that `run` describes made reports of `main` on one of
/// `events` in this repository.
fn is_of_main(run: &Value, args: &BaselineArgs) -> bool {
    run["head_branch"] == "main"
        && run["head_repository"]["id"].as_u64() == Some(args.repository)
        && run["event"]
            .as_str()
            .is_some_and(|event| args.events.iter().any(|wanted| wanted == event))
}

/// The run of the first of `artifacts` in the order of `rank` that is named
/// `name`, isn't expired, and that `accepts` takes. `rank` leaves out those
/// that can't be compared with.
fn first_by<K: Ord>(
    artifacts: &[Value],
    name: &str,
    time: Timestamp,
    rank: impl Fn(u64, &Value) -> Option<K>,
    mut accepts: impl FnMut(u64) -> Result<bool>,
) -> Result<Option<u64>> {
    let mut ranked: Vec<_> = artifacts
        .iter()
        .filter(|artifact| artifact["name"] == name && is_fresh(artifact, time, OLDEST_BASELINE))
        .filter_map(|artifact| {
            let run = &artifact["workflow_run"];
            let id = run["id"].as_u64()?;
            Some((rank(id, run)?, id))
        })
        .collect();
    ranked.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for (_, id) in ranked {
        if accepts(id)? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Which of the artifacts to compare with.
enum Before<'a> {
    /// That of the nearest of these commits, the first parent first: a run of
    /// an older commit may finish after that of a newer one.
    Commit(&'a [String]),
    /// That of the last run before this one: the night before.
    Run(u64),
}

fn chosen(
    artifacts: &[Value],
    name: &str,
    time: Timestamp,
    before: &Before<'_>,
    accepts: impl FnMut(u64) -> Result<bool>,
) -> Result<Option<u64>> {
    match before {
        Before::Commit(commits) => {
            let rank = |id, run: &Value| {
                let head = run["head_sha"].as_str()?;
                let place = commits.iter().position(|commit| commit == head)?;
                Some((place, std::cmp::Reverse(id)))
            };
            first_by(artifacts, name, time, rank, accepts)
        }
        Before::Run(current) => {
            let rank = |id, _: &Value| (id < *current).then_some(std::cmp::Reverse(id));
            first_by(artifacts, name, time, rank, accepts)
        }
    }
}

/// The first parent of the checkout and the commits before it.
fn ancestors(github: &GitHub) -> Result<Vec<String>> {
    let parent = git(&workspace_root()?, ["rev-parse", "HEAD^1"])?;
    let parent = String::from_utf8(parent)?;
    let commits = github.get(&format!("commits?sha={}&per_page=100", parent.trim()))?;
    let commits = commits.as_array().context("expected a list of commits")?;
    let shas = commits.iter().filter_map(|commit| commit["sha"].as_str());
    Ok(shas.map(str::to_owned).collect())
}

fn find_baseline(args: &BaselineArgs) -> Result<Option<u64>> {
    let github = GitHub::from_env()?;
    let artifacts = list(&github, &args.artifact)?;
    let nightly = args.events.iter().any(|event| event == "schedule");
    let commits = if nightly {
        Vec::new()
    } else {
        ancestors(&github)?
    };
    let before = if nightly {
        Before::Run(args.run)
    } else {
        Before::Commit(&commits)
    };
    chosen(
        &artifacts,
        &args.artifact,
        Timestamp::now(),
        &before,
        |id| Ok(id != args.run && is_of_main(&github.get(&format!("actions/runs/{id}"))?, args)),
    )
}

pub(super) fn baseline(args: &BaselineArgs) -> Result<()> {
    match find_baseline(args) {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => println!("no run of `main` has reports to compare with"),
        Err(error) => println!("::warning::the reports of `main` are unknown: {error:#}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use std::collections::BTreeMap;

    use super::super::combine::{CrateReport, Gold, Merged, Slice, Unit, UnitCrate};
    use super::super::model::{FileCoverage, Files};
    use super::*;

    fn artifact(id: u64, expired: bool) -> Value {
        json!({
            "name": "reports", "created_at": "2026-12-30T10:00:00Z", "expired": expired,
            "workflow_run": {"id": id},
        })
    }

    fn run(event: &str, commit: &str, repository: u64) -> Value {
        json!({
            "event": event, "head_branch": "gh-readonly-queue/main/pr-1", "head_sha": commit,
            "head_repository": {"id": repository},
        })
    }

    /// What a push to `main` takes, of the artifacts and their runs.
    fn taken(artifacts: Vec<Value>, run: &Value) -> Option<u64> {
        let current = Current {
            run: 99,
            event: "push".to_owned(),
            reference: "refs/heads/main".to_owned(),
            commit: "sha".to_owned(),
            branch: "main".to_owned(),
            repository: 42,
        };
        let now = "2026-12-30T12:00:00Z".parse().expect("a time");
        newest_of(artifacts, "reports", now, OLDEST, |id| {
            current.accepts(id, || Ok(run.clone()))
        })
        .expect("a search")
    }

    #[test]
    fn main_takes_the_report_of_its_merge_group() {
        let queue = run("merge_group", "sha", 42);
        assert_eq!(taken(vec![artifact(7, false)], &queue), Some(7));
    }

    #[test]
    fn a_missing_report_is_made_again() {
        assert_eq!(taken(Vec::new(), &run("merge_group", "sha", 42)), None);
    }

    /// A run that a newer group cancelled has uploaded no report, and one
    /// that has expired is gone.
    #[test]
    fn a_cancelled_group_and_an_expired_report_leave_nothing_to_take() {
        let mut cancelled = run("merge_group", "sha", 42);
        cancelled["conclusion"] = json!("cancelled");
        assert_eq!(taken(Vec::new(), &cancelled), None);
        assert_eq!(taken(vec![artifact(7, true)], &cancelled), None);
    }

    #[test]
    fn a_foreign_report_is_not_taken() {
        for foreign in [
            run("pull_request", "sha", 42),
            run("merge_group", "other", 42),
            run("merge_group", "sha", 7),
        ] {
            assert_eq!(taken(vec![artifact(7, false)], &foreign), None, "{foreign}");
        }
    }

    /// A checkout with a crate and a tool crate, and whole reports of it.
    fn reports() -> (tempfile::TempDir, Plan, Counted, PathBuf) {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        for (path, text) in [
            (".config/coverage.toml", "exclude = []\n"),
            ("crates/a/src/lib.rs", "fn a() {}\n"),
            ("crates/t/src/lib.rs", "fn t() {}\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            std::fs::write(path, text).expect("a file");
        }
        let counted = Counted::read(root, &["crates/a", "crates/t"]).expect("the sources");
        let tools = plan::CrateInfo {
            dir: "crates/t".to_owned(),
            test_crate: true,
            ..plan::CrateInfo::default()
        };
        let info = plan::CrateInfo {
            dir: "crates/a".to_owned(),
            ..plan::CrateInfo::default()
        };
        let work = plan::Work::Unit {
            crates: vec!["a".to_owned(), "t".to_owned()],
        };
        let plan = Plan {
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            jobs: vec![plan::Job {
                name: "unit".to_owned(),
                work,
                mise: String::new(),
                sync: String::new(),
                tools: BTreeSet::new(),
                save_cache: false,
            }],
            crates: BTreeMap::from([("a".to_owned(), info), ("t".to_owned(), tools)]),
        };
        let mut coverage = FileCoverage::default();
        coverage.lines.add(1, true);
        coverage.regions.add([1, 1, 1, 9], true);
        coverage.functions.add([1, 1], true);
        let figures = coverage.figures();
        let krate = |name: &str| CrateReport {
            total: figures,
            modules: BTreeMap::from([(format!("crates/{name}/src/lib.rs"), figures)]),
        };
        let unit = |name: &str| {
            let report = UnitCrate {
                report: krate(name),
                tests: 1,
                seconds: 1.0,
            };
            BTreeMap::from([(name.to_owned(), report)])
        };
        let report = Report {
            schema: 1,
            commit: "c".to_owned(),
            tree: "t".to_owned(),
            mode: Mode::Full,
            unit: Unit {
                total: figures,
                crates: unit("a"),
                test_crates: unit("t"),
            },
            gold: Some(Gold {
                all: Slice {
                    total: figures,
                    crates: BTreeMap::from([("a".to_owned(), krate("a"))]),
                },
                ..Gold::default()
            }),
            integration_tests: BTreeMap::new(),
        };
        let files = Files::from([("crates/a/src/lib.rs".to_owned(), coverage.clone())]);
        let merged = Merged {
            unit: files.clone(),
            tools: Files::from([("crates/t/src/lib.rs".to_owned(), coverage)]),
            gold: files,
        };
        let out = root.join("out");
        render::write(root, &out, &report, &merged, None, None).expect("written");
        (checkout, plan, counted, out)
    }

    #[test]
    fn whole_reports_of_the_content_are_restored() {
        let (_checkout, mut plan, counted, out) = reports();
        ensure_restorable(&out, &plan, &counted).expect("whole");
        assert!(
            render::page(&out)
                .expect("a page")
                .contains("## Test coverage")
        );
        plan.tree = "other".to_owned();
        assert!(ensure_restorable(&out, &plan, &counted).is_err());
    }

    #[test]
    fn a_report_that_lacks_a_file_or_a_figure_is_not_restored() {
        for name in [
            "report.json",
            "brief.md",
            "summary.md",
            "unit.lcov",
            "gold.lcov",
            "tools.lcov",
            "html/unit/index.html",
            "html/tools/index.html",
            "html/gold/index.html",
        ] {
            let (_checkout, plan, counted, out) = reports();
            std::fs::remove_file(out.join(name)).expect(name);
            assert!(ensure_restorable(&out, &plan, &counted).is_err(), "{name}");
        }
        let (_checkout, plan, counted, out) = reports();
        std::fs::write(out.join("unit.lcov"), "SF:other.rs\n").expect("a file");
        assert!(ensure_restorable(&out, &plan, &counted).is_err());
        // Reports of the changed crates alone, and without the gold report.
        let partial: [fn(&mut Report); 2] = [
            |report| report.mode = Mode::Changed,
            |report| report.gold = None,
        ];
        for change in partial {
            let (_checkout, plan, counted, out) = reports();
            let mut report = read_report(&out).expect("read").expect("a report");
            change(&mut report);
            let text = serde_json::to_string(&report).expect("JSON");
            std::fs::write(out.join("report.json"), text).expect("a file");
            let error = ensure_restorable(&out, &plan, &counted).expect_err("a part");
            assert!(error.to_string().contains("of a part"), "{error}");
        }
        let (_checkout, plan, counted, out) = reports();
        let mut report = read_report(&out).expect("read").expect("a report");
        report.unit.crates.clear();
        report.gold = Some(Gold::default());
        let text = serde_json::to_string(&report).expect("JSON");
        std::fs::write(out.join("report.json"), text).expect("a file");
        assert!(ensure_restorable(&out, &plan, &counted).is_err());
    }

    /// An older commit that finished later, and a newer one than the parent,
    /// aren't what a change is compared with, and a night is compared with
    /// the one before.
    #[test]
    fn the_baseline_is_of_the_nearest_ancestor_or_the_night_before() {
        let artifact = |run: u64, sha: &str, created: &str| {
            json!({
                "name": "reports", "created_at": created, "expired": false,
                "workflow_run": {"id": run, "head_sha": sha},
            })
        };
        let artifacts = [
            artifact(3, "newer", "2026-12-30T11:00:00Z"),
            artifact(2, "parent", "2026-12-30T09:00:00Z"),
            artifact(1, "older", "2026-12-30T10:00:00Z"),
        ];
        let now = "2026-12-30T12:00:00Z".parse().expect("a time");
        let pick = |before: Before<'_>| {
            chosen(&artifacts, "reports", now, &before, |_| Ok(true)).expect("a search")
        };
        let commits = ["parent".to_owned(), "older".to_owned()];
        assert_eq!(pick(Before::Commit(&commits)), Some(2));
        assert_eq!(pick(Before::Commit(&commits[1..])), Some(1));
        assert_eq!(pick(Before::Run(3)), Some(2));
        assert_eq!(pick(Before::Run(1)), None);
    }
}
