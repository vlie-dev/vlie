// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Takes the reports of an earlier run, as the debug build is taken: the queue
//! measures the commit of each entry, and `main` takes its exact entry's reports.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use clap::Args;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::combine::{Report, read_report};
use super::render;
use super::source::Counted;
use crate::ci::exact_build::{Current, is_fresh, newest_of};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::github::{GitHub, Transport};
use vlie_xtask_core::workspace::{git, workspace_root};
use vlie_xtask_verify::verify::coverage_plan::{self, Mode, Plan};

/// How long the reports of a commit are kept.
pub const OLDEST: SignedDuration = SignedDuration::from_hours(14 * 24);
/// The reports of `main` stay longer: a quiet month must not lose them.
const OLDEST_BASELINE: SignedDuration = SignedDuration::from_hours(90 * 24);
/// The workflow whose runs measure the commit that lands on `main`.
const WORKFLOW: &str = "ci.yml";
/// How long `find` waits for a run that is still measuring. The timeout of
/// the job that runs it is longer.
const WAIT: Duration = Duration::from_secs(150 * 60);
const POLL: Duration = Duration::from_secs(60);

#[derive(Args)]
pub struct FindArgs {
    #[command(flatten)]
    current: Current,
}

#[derive(Args)]
pub struct RestoreArgs {
    /// The folder with the downloaded reports.
    #[arg(long)]
    directory: PathBuf,
}

#[derive(Args)]
pub struct BaselineArgs {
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
/// and `run` when another run that this one trusts has it. While such a run of
/// this commit is still going, its reports are waited for: the required check
/// doesn't wait for them, so a push to `main` is often ahead of its group.
pub fn find(args: &FindArgs) -> Result<()> {
    let (_, tree) = coverage_plan::checked_out(&workspace_root()?)?;
    let name = format!("coverage-group-{tree}");
    actions::output("name", &name)?;
    let github = GitHub::from_env()?;
    let deadline = Instant::now() + WAIT;
    let found = find_with(&github, &name, &args.current, Timestamp::now, || {
        let wait = Instant::now() < deadline;
        if wait {
            std::thread::sleep(POLL);
        }
        wait
    });
    match found {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => writeln!(std::io::stdout(), "no run has measured this commit")
            .expect("writing task output"),
        // The run then measures itself, which is slower and no less right.
        Err(error) => writeln!(
            std::io::stdout(),
            "::warning::earlier reports are unknown: {error:#}"
        )
        .expect("writing task output"),
    }
    Ok(())
}

/// Searches the exact trusted runs and their artifacts in polling order.
pub fn find_with(
    github: &GitHub<impl Transport>,
    name: &str,
    current: &Current,
    mut now: impl FnMut() -> Timestamp,
    pause: impl FnMut() -> bool,
) -> Result<Option<u64>> {
    awaited(
        || still_measuring(github, current),
        || {
            newest_of(list(github, name)?, name, now(), OLDEST, |id| {
                current.accepts(id, || github.get(&format!("actions/runs/{id}")))
            })
        },
        pause,
    )
}

/// What `search` finds, asked again after each `pause` for as long as a run is
/// `measuring`.
pub fn awaited(
    mut measuring: impl FnMut() -> Result<bool>,
    mut search: impl FnMut() -> Result<Option<u64>>,
    mut pause: impl FnMut() -> bool,
) -> Result<Option<u64>> {
    loop {
        // Asked first: a run that ends between the two has uploaded by then.
        let running = measuring()?;
        let found = search()?;
        if found.is_some() || !running || !pause() {
            return Ok(found);
        }
        writeln!(
            std::io::stdout(),
            "waiting for the run that measures this commit"
        )
        .expect("writing task output");
    }
}

fn still_measuring(github: &GitHub<impl Transport>, current: &Current) -> Result<bool> {
    let commit = &current.commit;
    let endpoint = format!("actions/workflows/{WORKFLOW}/runs?head_sha={commit}&per_page=100");
    let runs = github.list(&endpoint, Some("workflow_runs"))?;
    any_unfinished(&runs, current)
}

/// Whether one of `runs`, other than this one, is yet to end and is one that
/// this run takes reports from.
pub fn any_unfinished(runs: &[Value], current: &Current) -> Result<bool> {
    for run in runs {
        let Some(id) = run["id"].as_u64() else {
            continue;
        };
        if id == current.run || !current.accepts(id, || Ok(run.clone()))? {
            continue;
        }
        let status = run["status"]
            .as_str()
            .context("trusted run has no status")?;
        if status != "completed" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn list(github: &GitHub<impl Transport>, name: &str) -> Result<Vec<Value>> {
    let endpoint = format!("actions/artifacts?name={name}&per_page=100");
    github.list(&endpoint, Some("artifacts"))
}

/// Refuses the reports in `directory` unless they are whole for the content
/// of `plan`: both reports of every crate with code, and every file.
pub fn ensure_restorable(
    directory: &Path,
    plan: &Plan,
    counted: &Counted,
    gold_inventory: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    let report = read_report(directory)?.context("there is no report")?;
    RestoreExpectation {
        plan,
        counted,
        gold_inventory,
    }
    .validate(directory, &report, &OsFiles)
}

/// The exact workspace and fixture inventory required of restored reports.
pub struct RestoreExpectation<'a> {
    /// Planned checkout and coverage mode.
    pub plan: &'a Plan,
    /// Counted sources of the checkout.
    pub counted: &'a Counted,
    /// Fixture identities expected from each gold division.
    pub gold_inventory: &'a BTreeMap<String, BTreeSet<String>>,
}

impl RestoreExpectation<'_> {
    /// Checks the parsed report against the exact workspace and its artifact files.
    ///
    /// # Errors
    /// Refuses a foreign or incomplete report, a different fixture inventory,
    /// or missing or incomplete artifact files.
    pub fn validate(
        &self,
        directory: &Path,
        report: &Report,
        fs: &impl ReadFileSystem,
    ) -> Result<()> {
        let Self {
            plan,
            counted,
            gold_inventory,
        } = self;
        ensure!(
            report.schema == super::combine::SCHEMA,
            "the report has a different schema"
        );
        ensure!(
            report.commit == plan.commit,
            "the report is of another commit"
        );
        ensure!(report.tree == plan.tree, "the report is of other content");
        ensure!(
            report.mode == Mode::Full && report.gold.is_some(),
            "the report is of a part"
        );
        report.ensure_whole(plan, counted)?;
        ensure!(
            &report.gold_inputs == *gold_inventory,
            "the report does not cover the full gold fixture inventory"
        );
        let gold = report.gold.as_ref().context("the gold report is missing")?;
        for (prefix, actual) in [
            (
                "kind:",
                gold.kinds
                    .keys()
                    .map(String::as_str)
                    .collect::<BTreeSet<_>>(),
            ),
            (
                "language:",
                gold.languages.keys().map(String::as_str).collect(),
            ),
        ] {
            let expected: BTreeSet<_> = gold_inventory
                .keys()
                .filter_map(|key| key.strip_prefix(prefix))
                .collect();
            ensure!(
                actual == expected,
                "the report lacks gold divisions for {prefix}"
            );
        }
        ensure_files(directory, report, fs)
    }
}

fn ensure_files(directory: &Path, report: &Report, fs: &impl ReadFileSystem) -> Result<()> {
    let read = |name: &str| {
        let text = fs
            .read_text(&directory.join(name))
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
        let text = fs
            .read_text(&directory.join(name))
            .with_context(|| format!("reading {name}"))?;
        if modules.is_empty() {
            continue;
        }
        ensure!(!text.is_empty(), "{name} is empty");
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
    let plan = coverage_plan::inventory(&root, Mode::Full)?;
    let dirs: Vec<_> = plan.crates.values().map(|info| info.dir.as_str()).collect();
    let counted = Counted::read(&root, &dirs)?;
    Ok((plan, counted))
}

pub fn restore(args: &RestoreArgs) -> Result<()> {
    let (plan, counted) = expected()?;
    let gold_inventory = coverage_plan::gold_inventory(&workspace_root()?)?;
    let restored = ensure_restorable(&args.directory, &plan, &counted, &gold_inventory)
        .and_then(|()| render::page(&args.directory));
    match &restored {
        // The job that would have written the summary is skipped.
        Ok(summary) => actions::summary(summary)?,
        Err(error) => writeln!(
            std::io::stdout(),
            "::warning::the earlier reports aren't taken: {error:#}"
        )
        .expect("writing task output"),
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
    let mut seen = BTreeSet::new();
    for (_, id) in ranked {
        if seen.insert(id) && accepts(id)? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Which of the artifacts to compare with.
pub enum Before<'a> {
    /// That of the nearest of these commits, the first parent first: a run of
    /// an older commit may finish after that of a newer one.
    Commit(&'a [String]),
    /// That of the last run before this one: the night before.
    Run(u64),
}

pub fn chosen(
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

pub fn baseline(args: &BaselineArgs) -> Result<()> {
    match find_baseline(args) {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => writeln!(
            std::io::stdout(),
            "no run of `main` has reports to compare with"
        )
        .expect("writing task output"),
        Err(error) => writeln!(
            std::io::stdout(),
            "::warning::the reports of `main` are unknown: {error:#}"
        )
        .expect("writing task output"),
    }
    Ok(())
}
