// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `summary.md`: the report for a reader, from the report alone.

use std::fmt::Write as _;

use super::performance::{show_limit, show_value};
use super::schema::{
    ArtifactStatus, CacheUse, Change, FigureReport, Finding, Measurement, Performance, Pipeline,
    Report, Sections, Status,
};

pub(super) fn render(report: &Report) -> String {
    let mut out = String::new();
    render_head(&mut out, report);
    render_findings(&mut out, "Failures", &report.findings, Status::Fail);
    render_findings(&mut out, "Warnings", &report.findings, Status::Warn);
    let jobs = report.jobs.iter();
    let jobs = jobs.map(|job| vec![job.name.clone(), job.result.clone()]);
    table(&mut out, "Jobs", &["Job", "Result"], jobs);
    render_performance(&mut out, &report.performance);
    render_checks(&mut out, &report.sections);
    render_release(&mut out, &report.sections);
    render_measurements(&mut out, &report.sections);
    let binaries = report.binaries.iter().map(|binary| {
        vec![
            binary.platform.clone(),
            binary.profile.to_owned(),
            binary.name.to_owned(),
            megabytes(binary.bytes),
        ]
    });
    table(
        &mut out,
        "Binaries",
        &["Platform", "Profile", "Binary", "Size"],
        binaries,
    );
    if let Some(cache) = &report.cache {
        render_cache(&mut out, cache);
    }
    let absent = report
        .artifacts
        .iter()
        .filter(|artifact| artifact.status != ArtifactStatus::Read)
        .map(|artifact| {
            let status = match artifact.status {
                ArtifactStatus::Read => "read",
                ArtifactStatus::Missing => "missing",
                ArtifactStatus::Skipped => "not needed",
                ArtifactStatus::Malformed => "malformed",
            };
            vec![
                artifact.name.clone(),
                artifact.section.to_string(),
                status.to_owned(),
            ]
        });
    table(
        &mut out,
        "Artifacts that weren't read",
        &["Artifact", "Section", "Status"],
        absent,
    );
    if let Some(coverage) = &report.coverage {
        // It has its own headings and tables, and is escaped where it is made.
        out.push('\n');
        out.push_str(coverage);
    }
    out
}

fn render_head(out: &mut String, report: &Report) {
    let title = match report.pipeline {
        Pipeline::Ci => "CI report",
        Pipeline::Nightly => "Nightly report",
        Pipeline::Prepare => "Release preparation report",
        Pipeline::Release => "Release report",
    };
    let count = |severity| {
        let findings = report.findings.iter();
        findings.filter(|found| found.severity == severity).count()
    };
    let (failures, warnings) = (count(Status::Fail), count(Status::Warn));
    let verdict = match report.status {
        Status::Pass => "Passed",
        Status::Warn => "Passed with warnings",
        Status::Fail => "Failed",
    };
    let run = &report.run;
    let mut facts = vec![
        format!("failures: {failures}"),
        format!("warnings: {warnings}"),
    ];
    facts.extend(
        run.commit
            .as_ref()
            .map(|commit| format!("commit {}", escape(commit))),
    );
    if let Some(id) = &run.id {
        facts.push(link(&format!("run {id}"), run.url.as_deref()));
    }
    facts.extend(
        run.event
            .as_ref()
            .map(|event| format!("event {}", escape(event))),
    );
    facts.push(escape(&run.time));
    // Writing to a string can't fail.
    let _ = writeln!(out, "# {title}\n\n**{verdict}**: {}.", facts.join(", "));
    if report.idle {
        let _ = writeln!(
            out,
            "\nThis night had nothing to check: the last one passed on the same commit."
        );
    }
}

fn render_findings(out: &mut String, title: &str, findings: &[Finding], severity: Status) {
    let mut findings = findings
        .iter()
        .filter(|finding| finding.severity == severity)
        .peekable();
    if findings.peek().is_none() {
        return;
    }
    let _ = writeln!(out, "\n## {title}\n");
    for finding in findings {
        let _ = writeln!(
            out,
            "- **{}**: {}",
            finding.section,
            escape(&finding.message)
        );
    }
}

fn render_performance(out: &mut String, performance: &Performance) {
    if performance.figures.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n## Performance\n");
    match &performance.previous {
        Some(run) => {
            let id = run.id.as_ref();
            let name = id.map_or_else(|| "an unknown run".to_owned(), |id| format!("run {id}"));
            let _ = writeln!(
                out,
                "Compared with {} of {}, {}.",
                link(&name, run.url.as_deref()),
                run.commit.as_ref().map_or_else(
                    || "an unknown commit".to_owned(),
                    |commit| format!("commit {}", escape(commit)),
                ),
                escape(&run.time)
            );
        }
        None => {
            let _ = writeln!(out, "There is no previous snapshot to compare with.");
        }
    }
    if !performance.notes.is_empty() {
        let _ = writeln!(out);
        for note in &performance.notes {
            let _ = writeln!(out, "- {}", escape(note));
        }
    }
    let attention: Vec<_> = performance
        .figures
        .iter()
        .filter(|figure| {
            let is_slower = figure
                .change
                .as_ref()
                .is_some_and(|change| change.regression);
            figure.status != Status::Pass || is_slower
        })
        .collect();
    if attention.is_empty() {
        let _ = writeln!(out, "\nEvery figure is within its budget and its noise.");
    } else {
        figures(out, attention.into_iter());
    }
    let _ = writeln!(
        out,
        "\n<details><summary>All {} figures</summary>",
        performance.figures.len()
    );
    figures(out, performance.figures.iter());
    let _ = writeln!(out, "\n</details>");
}

fn figures<'a>(out: &mut String, figures: impl Iterator<Item = &'a FigureReport>) {
    let percent =
        |value: Option<f64>| value.map_or_else(|| "–".to_owned(), |value| format!("{value:.1} %"));
    let rows = figures.map(|figure| {
        let show = |value: f64| show_value(figure.unit, value);
        let status = match (figure.status, figure.gated || figure.limit.is_none()) {
            (Status::Pass, _) => "pass",
            (Status::Fail, _) => "**fail**",
            (Status::Warn, true) => "warn",
            (Status::Warn, false) => "warn, not gated",
        };
        vec![
            figure.input.clone(),
            figure.name.clone(),
            figure.value.map_or_else(|| "missing".to_owned(), show),
            show_limit(figure).unwrap_or_else(|| "–".to_owned()),
            percent(figure.headroom_percent),
            percent(figure.spread_percent),
            figure.change.as_ref().map_or_else(
                || "–".to_owned(),
                |change| show_change(change, &show(change.previous)),
            ),
            status.to_owned(),
        ]
    });
    rows_of(
        out,
        &[
            "Input", "Figure", "Value", "Limit", "Headroom", "Spread", "Change", "Status",
        ],
        rows,
    );
}

fn show_change(change: &Change, previous: &str) -> String {
    let regression = if change.regression {
        ", regression"
    } else {
        ""
    };
    format!("{:+.1} % from {previous}{regression}", change.delta_percent)
}

fn render_checks(out: &mut String, sections: &Sections) {
    let corpus = sections.corpus.iter().map(|corpus| {
        vec![
            corpus.language.clone(),
            corpus.projects.to_string(),
            corpus.lines.to_string(),
            format!("{:.0} s", corpus.duration_secs),
            megabytes(corpus.peak_rss_bytes),
            corpus.errors.to_string(),
            corpus.added.to_string(),
            corpus.fixed.to_string(),
            corpus.crashed.len().to_string(),
            corpus.unsynced.join(", "),
            corpus.without_result.join(", "),
        ]
    });
    table(
        out,
        "Corpus",
        &[
            "Language",
            "Projects",
            "Lines",
            "Check time",
            "Highest peak RSS",
            "Errors",
            "Added",
            "Fixed",
            "Crashed",
            "Not synced",
            "No result",
        ],
        corpus,
    );
    let oracle = sections.oracle.iter().map(|oracle| {
        let counts = oracle.counts.iter();
        let counts: Vec<String> = counts
            .map(|count| format!("{} {}", count.name.replace('_', " "), count.value))
            .collect();
        vec![
            oracle.shard.clone(),
            oracle.compilers.join(", "),
            counts.join(", "),
        ]
    });
    table(
        out,
        "Compiler oracle",
        &["Shard", "Compilers", "Counts"],
        oracle,
    );
}

fn render_release(out: &mut String, sections: &Sections) {
    if let Some(info) = &sections.build_info {
        let row = vec![
            info.version.clone(),
            info.build_id.clone(),
            info.commit.clone(),
        ];
        let header = ["Version", "Build", "Commit"];
        table(out, "Build", &header, std::iter::once(row));
    }
    let signing = sections.signing.iter().map(|signing| {
        vec![
            signing.platform.clone(),
            signing.status.clone(),
            signing.verification.clone().unwrap_or_default(),
        ]
    });
    let header = ["Platform", "Status", "Check of the final archive"];
    table(out, "Signatures", &header, signing);
    if let Some(attestation) = &sections.attestation {
        let rows = [
            ("Build provenance", &attestation.provenance),
            ("SBOM", &attestation.sbom),
            ("Verification of the assets", &attestation.verification),
        ]
        .map(|(name, result)| {
            let result = result.as_deref().unwrap_or("unknown");
            vec![name.to_owned(), result.to_owned()]
        });
        table(out, "Attestations", &["Step", "Result"], rows.into_iter());
    }
    let seconds =
        |value: Option<f64>| value.map_or_else(|| "–".to_owned(), |value| format!("{value:.1} s"));
    if sections.first_use.iter().any(|trial| trial.checks_only) {
        let trials = sections
            .first_use
            .iter()
            .filter(|trial| trial.checks_only)
            .map(|trial| {
                vec![
                    trial.project.clone(),
                    trial.cache.clone(),
                    trial.error.clone().unwrap_or_else(|| "passed".to_owned()),
                ]
            });
        table(
            out,
            "First-use diagnostics",
            &["Project", "Caches", "Result"],
            trials,
        );
    }
    let trials = sections
        .first_use
        .iter()
        .filter(|trial| !trial.checks_only)
        .map(|trial| {
            vec![
                trial.project.clone(),
                trial.cache.clone(),
                seconds(trial.install_s),
                seconds(trial.first_syntax_s),
                seconds(trial.sync_end_s),
                seconds(trial.first_correct_semantic_s),
            ]
        });
    table(
        out,
        "First use",
        &[
            "Project",
            "Caches",
            "Installed",
            "First syntax error",
            "Synced",
            "First correct diagnostic",
        ],
        trials,
    );
    let pgo = sections.pgo_compare.iter().map(|pgo| {
        vec![
            pgo.platform.clone(),
            pgo.passes.join(" and "),
            pgo.runs.to_string(),
            format!("{:.0} ms", pgo.baseline_ms),
            format!("{:.0} ms", pgo.optimized_ms),
            format!("{:.3}", pgo.ratio),
        ]
    });
    table(
        out,
        "Optimization passes",
        &["Platform", "Passes", "Runs", "Plain", "Optimized", "Ratio"],
        pgo,
    );
}

/// What each benchmark ran under (`REQ-3920`).
fn render_measurements(out: &mut String, sections: &Sections) {
    let rows = [
        &sections.lsp_budgets,
        &sections.references,
        &sections.kotlin_probes,
        &sections.memory,
    ]
    .into_iter()
    .flatten()
    .map(|measurement: &Measurement| {
        let conditions = &measurement.conditions;
        let show = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".to_owned());
        vec![
            measurement.label.clone(),
            if measurement.gated { "yes" } else { "no" }.to_owned(),
            show(&conditions.revision),
            show(&conditions.profile),
            show(&conditions.machine),
            show(&conditions.runner_class),
            show(&conditions.cpu_model),
            show(&conditions.jobs),
            show(&conditions.cache),
            show(&conditions.load),
        ]
    });
    table(
        out,
        "Benchmark conditions",
        &[
            "Record",
            "Gated",
            "Revision",
            "Profile",
            "Machine",
            "Runner class",
            "CPU",
            "Jobs",
            "Stub cache",
            "Load",
        ],
        rows,
    );
}

fn render_cache(out: &mut String, cache: &CacheUse) {
    let compiler = cache.compiler.iter().map(|cache| {
        vec![
            cache.name.clone(),
            cache
                .hits
                .map_or_else(|| "Unavailable".to_owned(), |hits| hits.to_string()),
            cache
                .misses
                .map_or_else(|| "–".to_owned(), |misses| misses.to_string()),
            cache.bytes.map_or_else(|| "–".to_owned(), megabytes),
        ]
    });
    let header = ["Job", "Hits", "Misses", "Size"];
    table(out, "Compiler cache", &header, compiler);
}

fn megabytes(bytes: u64) -> String {
    let tenths = bytes / 100_000 + u64::from(bytes % 100_000 >= 50_000);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// Writes a section with a table, or nothing without a row.
fn table(out: &mut String, title: &str, header: &[&str], rows: impl Iterator<Item = Vec<String>>) {
    let mut rows = rows.peekable();
    if rows.peek().is_some() {
        let _ = writeln!(out, "\n## {title}");
        rows_of(out, header, rows);
    }
}

fn rows_of(out: &mut String, header: &[&str], rows: impl Iterator<Item = Vec<String>>) {
    let _ = writeln!(out, "\n| {} |", header.join(" | "));
    let _ = writeln!(out, "|{}", " --- |".repeat(header.len()));
    for row in rows {
        let cells: Vec<String> = row.iter().map(|cell| escape(cell)).collect();
        let _ = writeln!(out, "| {} |", cells.join(" | "));
    }
}

/// A link to `url`, or the text alone without one.
fn link(text: &str, url: Option<&str>) -> String {
    let text = escape(text);
    match url {
        Some(url) => format!("[{text}]({})", escape(url)),
        None => text,
    }
}

/// `text` on one line, so that a name from the data can neither end its cell or
/// its list item nor open an HTML element.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' | '|' | '[' | ']' => escaped.extend(['\\', character]),
            '<' => escaped.push_str("&lt;"),
            '&' => escaped.push_str("&amp;"),
            '\n' | '\r' => escaped.push(' '),
            _ => escaped.push(character),
        }
    }
    escaped
}
