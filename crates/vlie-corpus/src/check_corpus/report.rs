// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie-corpus check-corpus-report`: merge the run artifacts of separate
//! `check-corpus` runs, one per project as CI's corpus workflow makes them,
//! into one report.
//!
//! The report answers what someone fixing the corpus asks first: which
//! projects need attention, in what order, why, and where to look. It writes
//! `report.json`, every requested project's artifact in one run; `report.md`,
//! a page that ranks the projects worst first and links each added error to
//! its line at the project's pinned commit; and `summary.md`, the same page cut
//! to a byte limit for a CI run's summary, which holds at most 1 MiB.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Args;
use walkdir::WalkDir;

use super::artifact::{LISTED_ENTRIES, ProjectArtifact, RunArtifact, SyncStatus};
use super::baseline::BaselineEntry;
use super::projects::{self, Project};

/// Arguments for `vlie-corpus check-corpus-report`.
#[derive(Args)]
pub struct ReportArgs {
    /// A directory holding `check-corpus` run artifacts at any depth. Each
    /// `latest.json` is skipped, because it repeats earlier runs' projects.
    #[arg(long)]
    pub artifacts: PathBuf,
    /// The directory `report.json`, `report.md` and `summary.md` are written
    /// to.
    #[arg(long)]
    pub out: PathBuf,
    /// The projects the run was asked to check, comma-separated; every
    /// corpus project when omitted. One with no artifact is reported as
    /// having no result.
    #[arg(long, value_delimiter = ',')]
    pub projects: Vec<String>,
    /// The page of the run the artifacts came from, which the report links to
    /// for each project's job log.
    #[arg(long)]
    pub run_url: Option<String>,
    /// The most bytes `summary.md` holds; the project details that don't fit
    /// are left to `report.md`.
    #[arg(long, default_value_t = 1_000_000)]
    pub summary_limit: usize,
}

/// How much a project needs attention, worst first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    /// The project's job left no artifact: its download or sync failed, or
    /// the job timed out or was cancelled.
    NoResult,
    /// `vlie check` panicked, was killed or exited with neither 0 nor 1.
    Crashed,
    /// It reported an error its baseline doesn't name.
    Regressed,
    /// It has no baseline, so each error it reports waits for a verdict.
    NoBaseline,
    /// Checked without a model, so with no classpath.
    Unsynced,
    /// Synced, but some nested builds failed, so their modules lack
    /// dependencies.
    PartialSync,
    /// No error added, but its baseline was recorded in another or an unknown
    /// environment, so what it fixed is not compared (`REQ-3761`).
    StaleBaseline,
    /// No error added, and some baseline errors are gone.
    Fixed,
    /// It reported exactly what its baseline records, which a like
    /// measurement recorded.
    Clean,
}

impl Status {
    fn of(project: &ProjectArtifact) -> Self {
        if project.crashed {
            Self::Crashed
        } else if !project.has_baseline && project.counted > 0 {
            Self::NoBaseline
        } else if project.regressed || project.added > 0 {
            Self::Regressed
        } else if project.sync == SyncStatus::Unsynced {
            Self::Unsynced
        } else if !project.failed_builds.is_empty() || !project.unresolved_builds.is_empty() {
            Self::PartialSync
        } else if project.baseline_stale.is_some() {
            Self::StaleBaseline
        } else if project.fixed > 0 {
            Self::Fixed
        } else {
            Self::Clean
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::NoResult => "no result",
            Self::Crashed => "crashed",
            Self::Regressed => "regressed",
            Self::NoBaseline => "no baseline",
            Self::Unsynced => "not synced",
            Self::PartialSync => "partly synced",
            Self::StaleBaseline => "stale baseline",
            Self::Fixed => "fixed errors",
            Self::Clean => "clean",
        }
    }

    fn needs_attention(self) -> bool {
        self < Self::Fixed
    }
}

/// One expected project and what its run produced.
struct Row<'a> {
    project: &'a Project,
    status: Status,
    artifact: Option<&'a ProjectArtifact>,
}

/// Merge the artifacts under `args.artifacts`, write the report, and return
/// exit code 2 when a project crashed or left no result, 1 when one regressed
/// or has errors and no baseline, and 0 otherwise.
pub fn run(args: &ReportArgs) -> Result<ExitCode> {
    let expected = expected_projects(&args.projects)?;
    let runs = read_runs(&args.artifacts)?;
    let mut merged = merge(&runs);
    merged
        .projects
        .retain(|p| expected.iter().any(|e| e.name == p.name));
    let rows = rows(&expected, &merged.projects);
    let commits = commits(&merged.projects);

    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    let write = |name: &str, text: String| -> Result<PathBuf> {
        let path = args.out.join(name);
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    };
    let json = write("report.json", serde_json::to_string_pretty(&merged)? + "\n")?;
    let run_url = args.run_url.as_deref();
    write("report.md", render(&commits, &rows, run_url, usize::MAX))?;
    write(
        "summary.md",
        render(&commits, &rows, run_url, args.summary_limit),
    )?;
    println!("{}", summary_line(&rows));
    println!("Wrote the report beside {}", json.display());

    Ok(ExitCode::from(
        u8::try_from(exit_status(&rows)).unwrap_or(1),
    ))
}

/// 2 when a project crashed or left no result, 1 when one regressed or has
/// errors and no baseline, 0 otherwise.
fn exit_status(rows: &[Row<'_>]) -> i32 {
    match rows.iter().map(|row| row.status).min() {
        Some(Status::NoResult | Status::Crashed) => 2,
        Some(Status::Regressed | Status::NoBaseline) => 1,
        _ => 0,
    }
}

/// The projects named, in corpus order, or every project when none is.
fn expected_projects(names: &[String]) -> Result<Vec<&'static Project>> {
    let names: BTreeSet<&str> = names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    let unknown: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| !projects::all().any(|p| p.name == *name))
        .collect();
    if !unknown.is_empty() {
        bail!("no corpus project named {}", unknown.join(", "));
    }
    Ok(projects::all()
        .filter(|p| names.is_empty() || names.contains(p.name))
        .collect())
}

/// Every run artifact under `dir`, except the `latest.json` files. A file
/// that doesn't parse as a run is skipped with a warning, so one stray file
/// doesn't cost the whole report.
fn read_runs(dir: &Path) -> Result<Vec<RunArtifact>> {
    let mut runs = Vec::new();
    for entry in WalkDir::new(dir).sort_by_file_name() {
        let entry = entry.with_context(|| format!("reading {}", dir.display()))?;
        let path = entry.path();
        let is_run = path.extension().is_some_and(|e| e == "json")
            && path.file_name().is_some_and(|n| n != "latest.json");
        if !is_run {
            continue;
        }
        let raw =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        match serde_json::from_str::<RunArtifact>(&raw) {
            Ok(run) => runs.push(run),
            Err(e) => eprintln!("skipped {}: not a run artifact: {e}", path.display()),
        }
    }
    Ok(runs)
}

/// One run holding each project's latest measurement across `runs`. Its
/// commit is the one most of its projects were measured at, and its
/// duration is the runs' summed wall time, the machine time the run took.
fn merge(runs: &[RunArtifact]) -> RunArtifact {
    let mut latest: BTreeMap<&str, (u64, &ProjectArtifact)> = BTreeMap::new();
    for run in runs {
        for project in &run.projects {
            let newer = latest
                .get(project.name.as_str())
                .is_none_or(|(started, _)| run.started_unix >= *started);
            if newer {
                latest.insert(&project.name, (run.started_unix, project));
            }
        }
    }
    let projects: Vec<ProjectArtifact> = latest
        .into_values()
        .map(|(_, project)| project.clone())
        .collect();
    let commit = commits(&projects)
        .into_iter()
        .next()
        .map_or_else(|| "unknown".to_string(), |(commit, _)| commit.to_string());
    RunArtifact {
        commit,
        started_unix: runs.iter().map(|r| r.started_unix).min().unwrap_or(0),
        harness_jobs: runs.iter().map(|r| r.harness_jobs).max().unwrap_or(0),
        duration_secs: runs.iter().map(|r| r.duration_secs).sum(),
        projects,
    }
}

/// The commits the projects were measured at, with how many each, most
/// first and then by name.
fn commits(projects: &[ProjectArtifact]) -> Vec<(&str, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for project in projects {
        *counts.entry(project.commit.as_str()).or_default() += 1;
    }
    let mut commits: Vec<(&str, usize)> = counts.into_iter().collect();
    commits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    commits
}

/// A row per expected project, worst first and in corpus order within a
/// status.
fn rows<'a>(expected: &[&'a Project], measured: &'a [ProjectArtifact]) -> Vec<Row<'a>> {
    let by_name: BTreeMap<&str, &ProjectArtifact> =
        measured.iter().map(|p| (p.name.as_str(), p)).collect();
    let mut rows: Vec<Row<'a>> = expected
        .iter()
        .map(|project| {
            let artifact = by_name.get(project.name).copied();
            let status = artifact.map_or(Status::NoResult, Status::of);
            Row {
                project,
                status,
                artifact,
            }
        })
        .collect();
    rows.sort_by_key(|row| row.status);
    rows
}

fn summary_line(rows: &[Row<'_>]) -> String {
    let count = |status: Status| rows.iter().filter(|r| r.status == status).count();
    let out_of_memory = rows
        .iter()
        .filter(|r| r.artifact.is_some_and(|a| a.signal == Some(9)))
        .count();
    format!(
        "{} of {} project(s) checked: {} clean, {} with fixed errors, {} regressed, {} with no \
         baseline, {} crashed ({} out of memory), {} not synced, {} partly synced, {} with a stale \
         baseline, {} without a result.",
        rows.len() - count(Status::NoResult),
        rows.len(),
        count(Status::Clean),
        count(Status::Fixed),
        count(Status::Regressed),
        count(Status::NoBaseline),
        count(Status::Crashed),
        out_of_memory,
        count(Status::Unsynced),
        count(Status::PartialSync),
        count(Status::StaleBaseline),
        count(Status::NoResult),
    )
}

/// The Markdown page for `rows`, at most `limit` bytes: the project details
/// that would pass it are left out, and the page says so.
fn render(
    commits: &[(&str, usize)],
    rows: &[Row<'_>],
    run_url: Option<&str>,
    limit: usize,
) -> String {
    let mut md = String::new();
    match commits {
        [] => {
            let _ = writeln!(md, "# Corpus check\n");
        }
        [(commit, _)] => {
            let _ = writeln!(md, "# Corpus check at `{commit}`\n");
        }
        several => {
            let list: Vec<String> = several
                .iter()
                .map(|(commit, n)| format!("`{commit}` ({n} project(s))"))
                .collect();
            let _ = writeln!(
                md,
                "# Corpus check\n\nThe projects were measured at {} commits: {}.\n",
                several.len(),
                list.join(", ")
            );
        }
    }
    let _ = writeln!(md, "{}\n", summary_line(rows));

    let artifacts: Vec<&ProjectArtifact> = rows.iter().filter_map(|r| r.artifact).collect();
    let counted: usize = artifacts.iter().map(|a| a.counted).sum();
    let added: usize = artifacts.iter().map(|a| a.added).sum();
    let fixed: usize = artifacts.iter().map(|a| a.fixed).sum();
    let baseline: usize = artifacts.iter().map(|a| a.baseline).sum();
    let codes: BTreeSet<&str> = artifacts
        .iter()
        .flat_map(|a| a.by_code.keys().map(String::as_str))
        .collect();
    let _ = writeln!(
        md,
        "Errors: {counted} counted against {baseline} in the baselines, {added} added, {fixed} \
         fixed, across {} distinct code(s).\n",
        codes.len()
    );
    if let Some(url) = run_url {
        let _ = writeln!(md, "Job logs: <{url}>\n");
    }
    let _ = writeln!(
        md,
        "Reproduce one project locally with `cargo xtask check-corpus --project <name>`.\n"
    );

    let (attention, rest): (Vec<&Row<'_>>, Vec<&Row<'_>>) =
        rows.iter().partition(|r| r.status.needs_attention());
    if attention.is_empty() {
        let _ = writeln!(md, "No project needs attention.\n");
    } else {
        let _ = writeln!(md, "## Needs attention\n");
        table(&mut md, &attention);
    }
    if !rest.is_empty() {
        let _ = writeln!(
            md,
            "<details><summary>{} other project(s)</summary>\n",
            rest.len()
        );
        table(&mut md, &rest);
        let _ = writeln!(md, "</details>\n");
    }

    let detailed: Vec<&Row<'_>> = rows
        .iter()
        // A project checked against an earlier model keeps its status, and
        // its section is where its sync error shows (REQ-7925).
        .filter(|r| {
            r.status.needs_attention()
                || r.status == Status::Fixed
                || r.artifact
                    .is_some_and(|a| a.sync_error.is_some() || a.baseline_stale.is_some())
        })
        .collect();
    if detailed.is_empty() {
        return md;
    }
    let _ = writeln!(md, "## Details\n");
    // Room kept for the note that says what was left out.
    let budget = limit.saturating_sub(512);
    for (shown, row) in detailed.iter().enumerate() {
        let mut section = String::new();
        details(&mut section, row);
        if md.len() + section.len() > budget {
            let _ = writeln!(
                md,
                "The details of {} more project(s) are left out to keep this page under {limit} \
                 bytes; `report.md` in the run's `report` artifact holds them all.",
                detailed.len() - shown
            );
            break;
        }
        md.push_str(&section);
    }
    md
}

fn table(md: &mut String, rows: &[&Row<'_>]) {
    let _ = writeln!(
        md,
        "| Project | Status | Errors (baseline) | Added | Fixed | Sync | Check time | Peak memory |"
    );
    let _ = writeln!(md, "| --- | --- | ---: | ---: | ---: | --- | ---: | ---: |");
    for row in rows {
        let name = row.project.name;
        let Some(a) = row.artifact else {
            let _ = writeln!(md, "| {name} | {} | | | | | | |", row.status.label());
            continue;
        };
        let sync = match (a.sync, a.failed_builds.len(), a.unresolved_builds.len()) {
            (SyncStatus::Unsynced, ..) => "none".to_string(),
            (SyncStatus::Synced, 0, 0) => "synced".to_string(),
            (SyncStatus::Synced, 0, n) => format!("{n} build(s) with unresolved dependencies"),
            (SyncStatus::Synced, n, 0) => format!("{n} build(s) failed"),
            (SyncStatus::Synced, n, m) => {
                format!("{n} build(s) failed, {m} with unresolved dependencies")
            }
        };
        let baseline = if a.has_baseline {
            a.baseline.to_string()
        } else {
            "none".to_string()
        };
        let _ = writeln!(
            md,
            "| {name} | {} | {} ({baseline}) | {} | {} | {sync} | {:.0} s | {} |",
            row.status.label(),
            a.counted,
            a.added,
            a.fixed,
            a.duration_secs,
            memory(a.peak_rss_bytes).unwrap_or_default(),
        );
    }
    let _ = writeln!(md);
}

/// Peak memory in GiB, or `None` when the platform reported none.
fn memory(bytes: u64) -> Option<String> {
    (bytes > 0).then(|| format!("{:.1} GiB", bytes as f64 / f64::from(1u32 << 30)))
}

/// One project's section: what happened, and where to look.
fn details(md: &mut String, row: &Row<'_>) {
    let project = row.project;
    let _ = writeln!(md, "### {} — {}\n", project.name, row.status.label());
    let short = project.commit.get(..12).unwrap_or(project.commit);
    let _ = writeln!(
        md,
        "[{}](https://github.com/{}/tree/{}) at `{short}`.\n",
        project.repo, project.repo, project.commit
    );
    let Some(a) = row.artifact else {
        let _ = writeln!(
            md,
            "The project's job wrote no artifact: its download or sync failed, or the job timed \
             out or was cancelled. Read its job log.\n"
        );
        return;
    };
    if a.crashed {
        let memory = memory(a.peak_rss_bytes)
            .map(|m| format!(" at {m} peak memory"))
            .unwrap_or_default();
        let _ = writeln!(
            md,
            "{}, after {:.0} s{memory}.\n",
            a.ending(),
            a.duration_secs
        );
        if let Some(panic) = &a.panic {
            let _ = writeln!(md, "{}\n", fence(panic));
        }
    }
    if let Some(error) = &a.sync_error {
        // A failed refresh or a failed write leaves an earlier model, which
        // the check answers from.
        let effect = match a.sync {
            SyncStatus::Synced => {
                "The project's sync failed, so the check used the model an earlier sync wrote"
            }
            SyncStatus::Unsynced => {
                "The project has no usable model, so the check ran without a classpath"
            }
        };
        let _ = writeln!(md, "{effect}:\n\n{}\n", fence(error));
    }
    if !a.failed_builds.is_empty() {
        let _ = writeln!(
            md,
            "{} build(s) failed to sync, so their modules lack dependencies:\n",
            a.failed_builds.len()
        );
        for build in &a.failed_builds {
            let first = build.lines().next().unwrap_or_default();
            let _ = writeln!(md, "- {}", code(first));
        }
        let _ = writeln!(md);
    }
    if let Some(why) = &a.baseline_stale {
        let _ = writeln!(
            md,
            "The project's baseline is stale: {why}. Fixed errors are not compared; an error \
             the baseline doesn't name still fails.\n"
        );
    }
    if !a.unresolved_builds.is_empty() {
        let _ = writeln!(
            md,
            "{} build(s) left dependencies unresolved, so their modules lack them:\n",
            a.unresolved_builds.len()
        );
        for line in a.unresolved_builds.iter().flat_map(|build| build.lines()) {
            let _ = writeln!(md, "- {}", code(line));
        }
        let _ = writeln!(md);
    }
    if !a.has_baseline && a.counted > 0 {
        let _ = writeln!(
            md,
            "The project has no baseline, so each error it reports needs a verdict, a Vlie \
             defect or a true positive, before a baseline records it.\n"
        );
    }
    if !a.added_entries.is_empty() {
        entries(md, project, "added", &a.added_entries);
    } else if a.added > 0 {
        let _ = writeln!(
            md,
            "{} error(s) the baseline doesn't name; this artifact predates their locations.\n",
            a.added
        );
    }
    if !a.fixed_entries.is_empty() {
        entries(md, project, "fixed", &a.fixed_entries);
        let _ = writeln!(
            md,
            "Update the baseline when the owner asks, with \
             `mise run check-corpus-update-baseline {}`.\n",
            project.name
        );
    }
    if !a.top_files.is_empty() && a.added > 0 {
        let _ = writeln!(md, "Files with the most errors:\n");
        for (file, count) in a.top_files.iter().take(5) {
            let _ = writeln!(md, "- {count} in {}", link(project, file, None));
        }
        let _ = writeln!(md);
    }
}

/// `entries` by code, then the first [`LISTED_ENTRIES`] by location.
fn entries(md: &mut String, project: &Project, what: &str, entries: &[BaselineEntry]) {
    let mut by_code: BTreeMap<&str, usize> = BTreeMap::new();
    for entry in entries {
        *by_code.entry(entry.code.as_str()).or_default() += 1;
    }
    let mut codes: Vec<(&str, usize)> = by_code.into_iter().collect();
    codes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let codes: Vec<String> = codes
        .iter()
        .map(|(code, n)| format!("`{code}` {n}"))
        .collect();
    let _ = writeln!(
        md,
        "{} {what} error(s), by code: {}.\n",
        entries.len(),
        codes.join(", ")
    );
    for entry in entries.iter().take(LISTED_ENTRIES) {
        let _ = writeln!(
            md,
            "- `{}` {}",
            entry.code,
            link(project, &entry.file, Some(entry.line))
        );
    }
    if entries.len() > LISTED_ENTRIES {
        let _ = writeln!(
            md,
            "- … and {} more in `report.json`",
            entries.len() - LISTED_ENTRIES
        );
    }
    let _ = writeln!(md);
}

/// A link to `file`, at `line` when given, in the project's pinned commit.
/// The label is a code span and the path is percent-encoded, so a path with
/// a space, a bracket or an underscore still links and reads as itself.
fn link(project: &Project, file: &str, line: Option<u32>) -> String {
    let anchor = line.map(|l| format!("#L{l}")).unwrap_or_default();
    let label = line.map_or_else(|| file.to_string(), |l| format!("{file}:{l}"));
    format!(
        "[{}](https://github.com/{}/blob/{}/{}{anchor})",
        code(&label),
        project.repo,
        project.commit,
        percent_encode_path(file)
    )
}

/// `path` with every byte outside RFC 3986's unreserved set and `/`
/// percent-encoded.
fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The longest run of backticks in `text`.
fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// `text` in a fenced block whose fence no backtick run in it can close.
fn fence(text: &str) -> String {
    let ticks = "`".repeat((longest_backtick_run(text) + 1).max(3));
    format!("{ticks}text\n{}\n{ticks}", text.trim_end())
}

/// `text` as an inline code span, which renders tags, emphasis and links in
/// it as the characters they are.
fn code(text: &str) -> String {
    let ticks = "`".repeat(longest_backtick_run(text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check_corpus::artifact::tests::run;

    fn project(name: &str) -> &'static Project {
        projects::all().find(|p| p.name == name).unwrap()
    }

    fn statuses<'a>(rows: &[Row<'a>]) -> Vec<(&'a str, Status)> {
        rows.iter().map(|r| (r.project.name, r.status)).collect()
    }

    /// A project with no artifact reads as having no result, and comes first.
    #[test]
    fn a_project_without_an_artifact_has_no_result_and_ranks_first() {
        let measured = run("aaa", &[("hikaricp", 0)]).projects;
        let expected = [project("hikaricp"), project("disruptor")];
        let rows = rows(&expected, &measured);
        assert_eq!(
            statuses(&rows),
            [("disruptor", Status::NoResult), ("hikaricp", Status::Clean)]
        );
        assert_eq!(exit_status(&rows), 2);
    }

    /// Each status ranks in its place, and the exit code follows the worst.
    #[test]
    fn statuses_rank_the_worst_first() {
        let names = [
            "hikaricp",
            "disruptor",
            "jimfs",
            "slf4j",
            "junit4",
            "cglib",
            "ck",
        ];
        let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
        measured[0].fixed = 2;
        measured[1].crashed = true;
        measured[1].signal = Some(9);
        measured[2].added = 1;
        measured[2].regressed = true;
        measured[3].sync = SyncStatus::Unsynced;
        measured[5].failed_builds = vec!["sub: error".to_string()];
        measured[6].has_baseline = false;
        measured[6].counted = 3;
        measured[6].added = 3;
        measured[6].regressed = true;
        let expected: Vec<&Project> = names.into_iter().map(project).collect();
        let rows = rows(&expected, &measured);
        assert_eq!(
            statuses(&rows),
            [
                ("disruptor", Status::Crashed),
                ("jimfs", Status::Regressed),
                ("ck", Status::NoBaseline),
                ("slf4j", Status::Unsynced),
                ("cglib", Status::PartialSync),
                ("hikaricp", Status::Fixed),
                ("junit4", Status::Clean),
            ]
        );
        assert_eq!(exit_status(&rows), 2);
        assert_eq!(exit_status(&rows[1..]), 1);
        assert_eq!(exit_status(&rows[2..]), 1);
        assert_eq!(exit_status(&rows[3..]), 0);
    }

    /// A project with unresolved dependencies is partly synced, and its row
    /// and section say which builds failed and which only left them.
    #[test]
    fn unresolved_and_failed_builds_are_reported_apart() {
        let names = ["hikaricp", "cglib"];
        let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
        measured[0].unresolved_builds = vec![".: module :a: 1\nmodule :b: 1".to_string()];
        measured[1].failed_builds = vec!["sub: error".to_string()];
        measured[1].unresolved_builds = vec![".: module :c: 1".to_string()];
        let expected: Vec<&Project> = names.into_iter().map(project).collect();
        let rows = rows(&expected, &measured);
        assert!(rows.iter().all(|r| r.status == Status::PartialSync));

        let mut md = String::new();
        table(&mut md, &rows.iter().collect::<Vec<_>>());
        assert!(
            md.contains("| 1 build(s) with unresolved dependencies |"),
            "{md}"
        );
        assert!(
            md.contains("| 1 build(s) failed, 1 with unresolved dependencies |"),
            "{md}"
        );

        let mut md = String::new();
        for row in &rows {
            details(&mut md, row);
        }
        assert_eq!(md.matches("failed to sync").count(), 1, "{md}");
        assert_eq!(
            md.matches("left dependencies unresolved").count(),
            2,
            "{md}"
        );
        assert!(md.contains("- `module :b: 1`"), "{md}");
    }

    /// The latest run of a project wins, and the merged run keeps the
    /// harness's concurrency and names the commit most projects share.
    #[test]
    fn the_latest_run_of_a_project_wins() {
        let mut older = run("aaa", &[("hikaricp", 5), ("jimfs", 1)]);
        older.started_unix = 1;
        older.harness_jobs = 4;
        let mut newer = run("bbb", &[("hikaricp", 7)]);
        newer.started_unix = 2;
        let merged = merge(&[newer, older]);
        let counted: Vec<(&str, usize)> = merged
            .projects
            .iter()
            .map(|p| (p.name.as_str(), p.counted))
            .collect();
        assert_eq!(counted, [("hikaricp", 7), ("jimfs", 1)]);
        assert_eq!(merged.harness_jobs, 4);
        assert_eq!(commits(&merged.projects), [("aaa", 1), ("bbb", 1)]);
    }

    /// `latest.json` and a file that isn't a run are skipped.
    #[test]
    fn only_run_artifacts_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let one = run("aaa", &[("hikaricp", 1)]);
        std::fs::write(
            dir.path().join("aaa.json"),
            serde_json::to_string(&one).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("latest.json"),
            serde_json::to_string(&run("zzz", &[("jimfs", 9)])).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("other.json"), "{}").unwrap();
        let runs = read_runs(dir.path()).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].commit, "aaa");
    }

    /// An added error is listed with a link to its line at the pinned commit,
    /// and an out-of-memory kill is named as one.
    #[test]
    fn the_page_links_added_errors_and_names_an_out_of_memory_kill() {
        let mut measured = run("aaa", &[("hikaricp", 1), ("disruptor", 0)]).projects;
        measured[0].added = 1;
        measured[0].regressed = true;
        measured[0].added_entries = vec![BaselineEntry {
            file: "src/main/java/My File.java".to_string(),
            line: 12,
            code: "J06001".to_string(),
        }];
        measured[1].crashed = true;
        measured[1].signal = Some(9);
        let expected = [project("hikaricp"), project("disruptor")];
        let page = render(&[("aaa", 2)], &rows(&expected, &measured), None, usize::MAX);
        let hikari = project("hikaricp");
        assert!(page.contains(&format!(
            "[`src/main/java/My File.java:12`](https://github.com/{}/blob/{}/src/main/java/My%20File.java#L12)",
            hikari.repo, hikari.commit
        )));
        // The helper's artifacts record 1 s and no peak memory, so the
        // memory clause is left out.
        assert!(page.contains("most likely out of memory, after 1 s."));
        assert!(page.contains("1 added error(s), by code: `J06001` 1."));
    }

    /// REQ-7925: the page shows a sync error, and says whether the check ran
    /// without a classpath or against an earlier model.
    #[test]
    fn the_page_shows_a_sync_error_and_which_model_the_check_used() {
        for (sync, sentence) in [
            (SyncStatus::Unsynced, "ran without a classpath"),
            (SyncStatus::Synced, "used the model an earlier sync wrote"),
        ] {
            let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
            measured[0].sync = sync;
            measured[0].sync_error = Some("broken rule (module `:nested`)".to_string());
            let expected = [project("hikaricp")];
            let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
            assert!(page.contains(sentence), "{page}");
            assert!(page.contains("broken rule (module `:nested`)"), "{page}");
        }
    }

    /// REQ-3761: a stale baseline is named on the project's page, and an
    /// added error still reads as a regression.
    #[test]
    fn the_page_names_a_stale_baseline() {
        let mut measured = run("aaa", &[("hikaricp", 0)]).projects;
        measured[0].baseline_stale = Some("it was recorded on another machine".to_string());
        let expected = [project("hikaricp")];
        let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
        assert!(
            page.contains("baseline is stale: it was recorded on another machine"),
            "{page}"
        );

        // Counted in the summary and marked in the table, not read as clean.
        let stale = rows(&expected, &measured);
        assert_eq!(statuses(&stale), [("hikaricp", Status::StaleBaseline)]);
        assert!(summary_line(&stale).contains("1 with a stale baseline"));
        assert!(summary_line(&stale).contains("0 clean"));
        assert!(page.contains("| hikaricp | stale baseline |"), "{page}");
        assert_eq!(exit_status(&stale), 0, "staleness alone does not fail");

        measured[0].added = 1;
        let regressed = rows(&expected, &measured);
        assert_eq!(statuses(&regressed), [("hikaricp", Status::Regressed)]);
    }

    /// REQ-3761: a stale regressed project's report names the recorded and
    /// current machine and toolchain before listing added errors.
    #[test]
    fn a_stale_regressed_project_names_its_required_environment_before_added_errors() {
        use crate::check_corpus::environment::{Environment, tests::env};

        let recorded = env("arm64-worker", "linux-aarch64-7ea5bc1988f5de60");
        let current = env(
            "github-actions-ubuntu-24.04",
            "linux-x86_64-117216f71a0df925",
        );
        let mut measured = run("aaa", &[("hikaricp", 1)]).projects;
        measured[0].baseline_stale = Environment::compare(Some(&recorded), Some(&current))
            .staleness()
            .map(str::to_owned);
        measured[0].added = 1;
        measured[0].regressed = true;
        measured[0].added_entries = vec![BaselineEntry {
            file: "src/main/java/A.java".to_string(),
            line: 7,
            code: "J06004".to_string(),
        }];

        let expected = [project("hikaricp")];
        let page = render(&[("aaa", 1)], &rows(&expected, &measured), None, usize::MAX);
        let stale_pos = page
            .find("The project's baseline is stale:")
            .expect("stale notice in details");
        let added_pos = page
            .find("1 added error(s)")
            .expect("added errors in details");
        assert!(stale_pos < added_pos, "{page}");
        let before_errors = &page[stale_pos..added_pos];
        assert!(before_errors.contains("arm64-worker"), "{before_errors}");
        assert!(
            before_errors.contains("linux-aarch64-7ea5bc1988f5de60"),
            "{before_errors}"
        );
        assert!(
            before_errors.contains("github-actions-ubuntu-24.04"),
            "{before_errors}"
        );
        assert!(
            before_errors.contains("linux-x86_64-117216f71a0df925"),
            "{before_errors}"
        );
    }

    /// Text holding backticks can't close the fence or the span around it.
    #[test]
    fn fences_and_spans_outlast_the_backticks_inside() {
        assert_eq!(
            fence("panic at ```x```"),
            "````text\npanic at ```x```\n````"
        );
        assert_eq!(fence("plain"), "```text\nplain\n```");
        assert_eq!(
            code("<artifactId>a_b</artifactId>"),
            "`<artifactId>a_b</artifactId>`"
        );
        assert_eq!(code("a `b` c"), "``a `b` c``");
        assert_eq!(code("`edge"), "`` `edge ``");
    }

    /// Past the limit the page drops project details and says where they are.
    #[test]
    fn the_summary_stays_under_its_limit() {
        let names = ["hikaricp", "disruptor", "jimfs"];
        let mut measured = run("aaa", &names.map(|n| (n, 0))).projects;
        for project in &mut measured {
            project.crashed = true;
            project.panic = Some("x".repeat(2000));
        }
        let expected: Vec<&Project> = names.into_iter().map(project).collect();
        let rows = rows(&expected, &measured);
        let full = render(&[("aaa", 3)], &rows, None, usize::MAX);
        let cut = render(&[("aaa", 3)], &rows, None, 4000);
        assert!(cut.len() <= 4000, "{} bytes", cut.len());
        assert!(cut.contains("more project(s) are left out"));
        assert!(!full.contains("left out"));
    }

    /// Runs measured at several commits name each commit in the header.
    #[test]
    fn a_report_over_several_commits_names_them() {
        let measured = run("aaa", &[("hikaricp", 0)]).projects;
        let rows = rows(&[project("hikaricp")], &measured);
        let page = render(&[("aaa", 2), ("bbb", 1)], &rows, None, usize::MAX);
        assert!(page.contains("measured at 2 commits: `aaa` (2 project(s)), `bbb` (1 project(s))"));
    }

    /// An unknown project name fails before anything is read.
    #[test]
    fn an_unknown_project_name_is_refused() {
        assert!(expected_projects(&["no-such-project".to_string()]).is_err());
        assert_eq!(
            expected_projects(&[]).unwrap().len(),
            projects::all().count()
        );
    }
}
