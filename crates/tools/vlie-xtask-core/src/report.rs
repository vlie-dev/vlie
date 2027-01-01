// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reports of the pipelines: `cargo xtask ci report`, `nightly report`, and
//! `release report`.
//!
//! The last job of a pipeline downloads the artifacts of the run, a folder for
//! each, and runs one of these. It writes `report.json`, `summary.md`, which is
//! rendered from the report alone, and `perf-snapshot.json`, the figures that
//! the next run is compared with. `schema.rs` documents the shape.

mod expected;
mod gather;
mod inputs;
mod markdown;
mod performance;
mod schema;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Serialize;

use crate::actions;
use inputs::NeededJob;
use performance::Snapshot;
use schema::{Cause, Finding, Pipeline, Report, Run, SCHEMA_VERSION, Section, Status};

/// The job of every pipeline that writes the report, and the name that a report
/// gives a failure of its own.
pub const JOB: &str = "report";
/// The output of `nightly report` with the jobs that its failures come from.
pub const FAILED: &str = "failed";

#[derive(Args)]
struct ReportArgs {
    /// The directory with a folder for each downloaded artifact, named after
    /// it.
    #[arg(long)]
    artifacts: PathBuf,
    /// The `needs` context of the job as JSON.
    #[arg(long, env = "NEEDS_JSON", hide_env_values = true)]
    needs: String,
    /// The `perf-snapshot.json` of the run to compare with. A file that doesn't
    /// exist is no snapshot.
    #[arg(long)]
    previous: Option<PathBuf>,
    /// The directory for `report.json`, `summary.md`, and `perf-snapshot.json`.
    #[arg(long)]
    out: PathBuf,
    #[command(flatten)]
    run: RunArgs,
}

/// The run, from the variables that every step has.
#[derive(Args, Default)]
struct RunArgs {
    #[arg(long, env = "GITHUB_SHA")]
    commit: Option<String>,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run_id: Option<String>,
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    event: Option<String>,
    #[arg(long, env = "GITHUB_REPOSITORY")]
    repository: Option<String>,
    #[arg(long, env = "GITHUB_SERVER_URL")]
    server_url: Option<String>,
}

/// Arguments for `cargo xtask ci report`.
#[derive(Args)]
pub struct CiReportArgs {
    #[command(flatten)]
    report: ReportArgs,
}

/// Arguments for `cargo xtask nightly report`.
#[derive(Args)]
pub struct NightlyReportArgs {
    #[command(flatten)]
    report: ReportArgs,
}

/// Arguments for `cargo xtask release report`.
#[derive(Args)]
pub struct ReleaseReportArgs {
    /// Which of the two workflows of a release ran.
    #[arg(long)]
    stage: Stage,
    #[command(flatten)]
    report: ReportArgs,
}

#[derive(Clone, Copy, ValueEnum)]
enum Stage {
    /// Release preparation, before the tag.
    Prepare,
    /// The release itself.
    Release,
}

/// Generates the CI pipeline report and summary.
pub fn ci(args: &CiReportArgs) -> Result<()> {
    run(Pipeline::Ci, &args.report)
}

/// Generates the nightly pipeline report and summary.
pub fn nightly(args: &NightlyReportArgs) -> Result<()> {
    run(Pipeline::Nightly, &args.report)
}

/// Generates the release pipeline report and summary.
pub fn release(args: &ReleaseReportArgs) -> Result<()> {
    let pipeline = match args.stage {
        Stage::Prepare => Pipeline::Prepare,
        Stage::Release => Pipeline::Release,
    };
    run(pipeline, &args.report)
}

/// Writes the files and the summary page, and fails when the report does. What
/// failed in the run is in the report, so the files are there after every run.
fn run(pipeline: Pipeline, args: &ReportArgs) -> Result<()> {
    let (report, snapshot) = build(
        pipeline,
        args.run.describe(),
        &args.artifacts,
        &args.needs,
        args.previous.as_deref(),
    );
    let summary = markdown::render(&report);
    fs::create_dir_all(&args.out).with_context(|| format!("creating {}", args.out.display()))?;
    write_json(&args.out.join("report.json"), &report)?;
    write(&args.out.join("summary.md"), &summary)?;
    write_json(&args.out.join("perf-snapshot.json"), &snapshot)?;
    actions::summary(&summary)?;
    // It comes last, so a report that isn't written names nothing.
    if pipeline == Pipeline::Nightly {
        let failed: Vec<_> = report.failed.iter().map(String::as_str).collect();
        actions::output(FAILED, &failed.join(" "))?;
    }
    let failures = report
        .findings
        .iter()
        .filter(|finding| finding.severity == Status::Fail)
        .count();
    ensure!(failures == 0, "failures in the report: {failures}");
    Ok(())
}

/// The report of a run whose jobs are `needs`, and the snapshot of its figures.
fn build(
    pipeline: Pipeline,
    run: Run,
    artifacts: &Path,
    needs: &str,
    previous: Option<&Path>,
) -> (Report, Snapshot) {
    let mut findings = Vec::new();
    let jobs: BTreeMap<String, NeededJob> = serde_json::from_str(needs).unwrap_or_else(|error| {
        let message = format!("the results of the needed jobs are malformed: {error}");
        findings.push(Finding::fail(Section::Jobs, message));
        BTreeMap::new()
    });
    let gathered = gather::gather(pipeline, artifacts, &jobs);
    findings.extend(gathered.findings);
    let previous = match previous.map(read_snapshot) {
        Some(Ok(snapshot)) => snapshot,
        Some(Err(finding)) => {
            findings.push(finding);
            None
        }
        None => None,
    };
    let (performance, problems) = performance::judge(&gathered.measured, previous.as_ref());
    findings.extend(problems);
    // The sort is stable, so the findings of one severity keep their order.
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
    let snapshot = performance::snapshot(pipeline, &run, &gathered.measured);
    let report = Report {
        schema_version: SCHEMA_VERSION,
        pipeline,
        status: findings
            .first()
            .map_or(Status::Pass, |finding| finding.severity),
        run,
        idle: gathered.idle,
        failed: failed(pipeline, &jobs, &findings),
        findings,
        jobs: gathered.jobs,
        artifacts: gathered.artifacts,
        binaries: gathered.binaries,
        cache: gathered.cache,
        sections: gathered.sections,
        performance,
        coverage: gathered.coverage,
    };
    (report, snapshot)
}

/// The jobs that the failures come from, and [`JOB`] for the report's own.
fn failed(
    pipeline: Pipeline,
    jobs: &BTreeMap<String, NeededJob>,
    findings: &[Finding],
) -> BTreeSet<String> {
    let succeeded = |job: &str| jobs.get(job).is_none_or(|job| job.result == "success");
    findings
        .iter()
        .filter(|finding| finding.severity == Status::Fail)
        .map(|finding| {
            let job = expected::job(pipeline, finding.section);
            match &finding.cause {
                Cause::Report => JOB,
                Cause::Job(name) => name,
                Cause::Verdict => job.unwrap_or(JOB),
                Cause::Artifact => job.filter(|job| !succeeded(job)).unwrap_or(JOB),
            }
            .to_owned()
        })
        .collect()
}

/// The snapshot in `path`, or `None` when there is no such file. A snapshot of
/// another version is only a warning, so that a new version can follow an old
/// one.
fn read_snapshot(path: &Path) -> Result<Option<Snapshot>, Finding> {
    let malformed = |error: &dyn std::fmt::Display| {
        let message = format!("the previous snapshot is malformed: {error}");
        Finding::fail(Section::Performance, message)
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(malformed(&error)),
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| malformed(&error))?;
    let version = &value["schema_version"];
    if version.is_u64() && *version != SCHEMA_VERSION {
        let message = format!("the previous snapshot has the version {version}, which isn't read");
        return Err(Finding::warn(Section::Performance, message));
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|error| malformed(&error))
}

impl RunArgs {
    fn describe(&self) -> Run {
        let given = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
        let id = given(&self.run_id);
        let url = given(&self.server_url)
            .zip(given(&self.repository))
            .zip(id.as_ref())
            .map(|((server, repository), id)| format!("{server}/{repository}/actions/runs/{id}"));
        Run {
            commit: given(&self.commit),
            id,
            url,
            event: given(&self.event),
            time: jiff::Timestamp::now()
                .strftime("%Y-%m-%dT%H:%M:%SZ")
                .to_string(),
        }
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write(path, &(serde_json::to_string_pretty(value)? + "\n"))
}

fn write(path: &Path, text: &str) -> Result<()> {
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}
