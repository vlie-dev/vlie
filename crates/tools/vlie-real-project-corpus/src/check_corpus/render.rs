// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rendering real-project corpus run reports, deltas, and diagnostic coverage.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{ProjectReport, artifact, baseline, environment, projects, stats};

pub fn exit_status(reports: &[artifact::ProjectArtifact]) -> u8 {
    if reports.iter().any(|p| p.crashed) {
        2
    } else if reports.iter().any(|p| p.regressed) {
        1
    } else {
        0
    }
}

#[derive(Clone, Copy)]
pub enum Detail {
    All,
    Changes,
}

pub struct ReportContext<'a> {
    pub previous: Option<&'a artifact::RunArtifact>,
    pub environment: Option<&'a environment::Environment>,
    pub commit: &'a str,
    pub detail: Detail,
}

pub struct RenderedRun {
    pub stdout: String,
    pub stderr: String,
    pub status: u8,
    pub artifacts: Vec<artifact::ProjectArtifact>,
}

pub fn render_reports(
    mut reports: Vec<(&projects::Project, ProjectReport)>,
    context: &ReportContext<'_>,
) -> RenderedRun {
    let position: BTreeMap<&str, usize> = projects::all()
        .enumerate()
        .map(|(i, p)| (p.name, i))
        .collect();
    reports.sort_by_key(|(project, _)| position.get(project.name).copied());
    let mut artifacts = Vec::with_capacity(reports.len());
    for (_, report) in &mut reports {
        report.artifact.commit = context.commit.to_owned();
        report.artifact.crashed = report.crashed;
        report.artifact.regressed = report.regressed;
        artifacts.push(report.artifact.clone());
    }
    let history = context
        .previous
        .map(artifact::RunArtifact::by_name)
        .unwrap_or_default();
    let mut summary: Vec<_> = artifacts.iter().collect();
    summary.sort_by_key(|p| (!p.regressed, !p.crashed));
    let mut out = String::from("Since each project's previous run:\n");
    let mut err = String::new();
    let mut unchanged = BTreeSet::new();
    for project in summary {
        let before = history.get(project.name.as_str()).copied();
        if render_delta(&mut out, &mut err, project, before, context.environment) {
            unchanged.insert(project.name.as_str());
        }
    }
    for (project, report) in reports {
        if matches!(context.detail, Detail::All) || !unchanged.contains(project.name) {
            let short_commit = project.commit.get(..12).unwrap_or(project.commit);
            let _ = writeln!(
                out,
                "\n=== {} ({} {} at {}) ===",
                project.name, project.repo, project.branch, short_commit
            );
            out.push_str(&report.stdout);
        }
        if !report.stderr.is_empty() {
            let _ = writeln!(err, "\n=== {} ===", project.name);
            err.push_str(&report.stderr);
        }
    }
    out.push_str(&report_coverage(&artifacts));
    RenderedRun {
        stdout: out,
        stderr: err,
        status: exit_status(&artifacts),
        artifacts,
    }
}

/// Which implemented diagnostic codes the corpus never exercises.
///
/// A code that never fires on twenty real projects is a code the corpus does not
/// protect — it rests entirely on gold fixtures. The list is actionable twice
/// over: it names those codes, and it says what kind of project the corpus is
/// missing. It is also the honest denominator for any claim about corpus
/// strength.
pub fn report_coverage(projects: &[artifact::ProjectArtifact]) -> String {
    let observed = artifact::observed_codes(projects);
    let implemented: BTreeSet<_> = vlie_diagnostics::DiagnosticKind::ALL
        .iter()
        .map(|kind| kind.code())
        .collect();
    let never: Vec<_> = implemented
        .iter()
        .copied()
        .filter(|code| !observed.contains(*code))
        .collect();
    format!(
        "\nCoverage: {} of {} implemented code(s) observed on the corpus ({} unexercised).\n  Implemented: {}\n  Observed: {}\n  Never observed: {}\n",
        implemented.len() - never.len(),
        implemented.len(),
        never.len(),
        implemented.into_iter().collect::<Vec<_>>().join(", "),
        observed.into_iter().collect::<Vec<_>>().join(", "),
        never.join(", ")
    )
}

pub fn render_delta(
    out: &mut String,
    err: &mut String,
    project: &artifact::ProjectArtifact,
    before: Option<&artifact::ProjectArtifact>,
    environment: Option<&environment::Environment>,
) -> bool {
    let comparable = before.filter(|p| {
        environment::Environment::compare(p.environment.as_ref(), environment).is_comparable()
    });
    let unchanged = comparable.is_some_and(|p| {
        project.measured()
            && !project.regressed
            && p.measured()
            && p.exclusions == project.exclusions
            && p.model_incomplete == project.model_incomplete
            && p.counted == project.counted
            && p.by_code == project.by_code
            && p.added_entries == project.added_entries
            && p.fixed_entries == project.fixed_entries
            && p.added == project.added
            && p.fixed == project.fixed
            && p.crashed == project.crashed
            && p.regressed == project.regressed
            && p.sync == project.sync
            && p.sync_error == project.sync_error
            && p.failed_builds == project.failed_builds
            && p.unresolved_builds == project.unresolved_builds
            && p.parse_failure_files == project.parse_failure_files
            && p.unresolved_per_kloc == project.unresolved_per_kloc
            && p.top_files == project.top_files
            && p.distinct_file_code == project.distinct_file_code
            && p.distinct_codes == project.distinct_codes
            && p.baseline == project.baseline
            && p.has_baseline == project.has_baseline
            && p.baseline_stale == project.baseline_stale
    });
    if let Some(p) = comparable {
        let _ = writeln!(
            err,
            "  {}: {:.2}s -> {:.2}s, peak RSS {} -> {} bytes",
            project.name,
            p.duration_secs,
            project.duration_secs,
            p.peak_rss_bytes,
            project.peak_rss_bytes
        );
    } else {
        let _ = writeln!(
            err,
            "  {}: {:.2}s, peak RSS {} bytes",
            project.name, project.duration_secs, project.peak_rss_bytes
        );
    }
    if project.crashed {
        let _ = writeln!(
            out,
            "  {} CRASH: {}; {}",
            project.name,
            project.ending(),
            project.sync_label()
        );
        return false;
    }
    if project.determinism {
        let outcome = if project.regressed {
            "NONDETERMINISTIC"
        } else {
            "deterministic across two runs"
        };
        let _ = writeln!(
            out,
            "  {}: {outcome}; {}",
            project.name,
            project.sync_label()
        );
        return false;
    }
    if unchanged {
        let _ = write!(
            out,
            "  {} unchanged ({} counted)",
            project.name, project.counted
        );
        render_health(out, project);
        render_conditions(out, project);
        for (file, count) in &project.top_files {
            let _ = write!(out, "; {file} ({count})");
        }
        for exclusion in &project.exclusions {
            let _ = write!(
                out,
                "; {}",
                exclusion.to_string().replace(['\r', '\n'], " ")
            );
        }
        out.push('\n');
        return true;
    }
    let comparable = comparable.filter(|p| p.measured());
    let status = if project.regressed { " REGRESSION" } else { "" };
    let _ = write!(out, "  {}{status}: ", project.name);
    match (before, comparable) {
        (_, Some(p)) => {
            let _ = writeln!(
                out,
                "{} -> {} counted since {}",
                p.counted, project.counted, p.commit
            );
        }
        (None, _) => {
            let _ = writeln!(out, "first run ({} counted)", project.counted);
        }
        (Some(p), _) if !p.measured() => {
            let _ = writeln!(
                out,
                "previous run (since {}) did not measure counted diagnostics; {} counted",
                p.commit, project.counted
            );
        }
        (Some(p), _) => {
            let _ = writeln!(
                out,
                "previous run (since {}) was in another or an unknown environment",
                p.commit
            );
        }
    }
    let _ = writeln!(out, "    {} added entries", project.added);
    render_entries(out, &project.added_entries);
    if let Some(p) = comparable {
        for (code, was, now) in stats::code_deltas(&project.by_code, &p.by_code) {
            let _ = writeln!(out, "    {code}: {was} -> {now}");
        }
    }
    if project.baseline_stale.is_none() && project.has_baseline {
        let _ = writeln!(out, "    {} fixed entries", project.fixed);
        render_entries(out, &project.fixed_entries);
    }
    out.push_str("    health");
    render_health(out, project);
    render_conditions(out, project);
    out.push('\n');
    false
}

fn render_health(out: &mut String, project: &artifact::ProjectArtifact) {
    let _ = write!(
        out,
        "; {}; {} failed builds, {} builds with unresolved dependencies; {} distinct (file, code), {} distinct code(s), {} file(s) with syntax errors, {:.2} unresolved/kloc",
        project.sync_label(),
        project.failed_builds.len(),
        project.unresolved_builds.len(),
        project.distinct_file_code,
        project.distinct_codes,
        project.parse_failure_files,
        project.unresolved_per_kloc
    );
}

fn render_conditions(out: &mut String, project: &artifact::ProjectArtifact) {
    if let Some(error) = &project.sync_error {
        let _ = write!(
            out,
            "; sync or model load failed: {}",
            error.replace(['\r', '\n'], " ")
        );
    }
    if let Some(stale) = &project.baseline_stale {
        let _ = write!(
            out,
            "; baseline is stale: {}; fixed errors are not compared",
            stale.replace(['\r', '\n'], " ")
        );
    } else if !project.has_baseline {
        out.push_str("; no baseline; fixed errors are not compared");
    }
}

fn render_entries(out: &mut String, entries: &[baseline::BaselineEntry]) {
    for entry in entries.iter().take(artifact::LISTED_ENTRIES) {
        let _ = writeln!(out, "      {} {}:{}", entry.code, entry.file, entry.line);
    }
    if entries.len() > artifact::LISTED_ENTRIES {
        let _ = writeln!(
            out,
            "      ... and {} more",
            entries.len() - artifact::LISTED_ENTRIES
        );
    }
}
