// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nightly release benchmark verdicts and editing-session measurements.

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use serde_json::json;

use super::sources::Gaps;
use super::{Class, REQUEST_TIMEOUT, percentile, report, sample, tokens};
use crate::bench::budgets::Budget;
use crate::bench::record::{Bound, Figure, Record, Unit};
use crate::bench::servers::sampler::{Sampler, resident_at};
use crate::bench::soak::{COMPLETION_EVERY, EDITS, PACE, WINDOW, space_edit};
use crate::bench::summary;
use crate::facts::check::completion_has;
use crate::facts::positions::{Expected, Site};
use crate::facts::schema::Pos;
use crate::lsp_client::{Client, InFlight, Response};
use vlie_common::SyntaxKind;
use vlie_parser::{ParseMode, SyntaxNode, parse_kotlin};

fn completion_figure(window: usize) -> String {
    format!("soak completion p95 window {window}")
}

fn memory_figure(window: usize) -> String {
    format!("soak RSS window {window}")
}

const GROWTH: &str = "soak RSS growth";

/// How far the last RSS window of one session's soak is above its first, in
/// percent, or `None` when the session lacks a window. Only the windows of one
/// session compare, because each starts a server of its own.
pub(super) fn growth(figures: &[Figure]) -> Option<Figure> {
    let windows: Option<Vec<f64>> = (1..=EDITS / WINDOW)
        .map(|window| {
            let name = memory_figure(window);
            let figure = figures.iter().find(|figure| figure.name == name)?;
            figure.samples.first().copied().filter(|&rss| rss > 0.0)
        })
        .collect();
    let windows = windows?;
    let (first, last) = (windows.first()?, windows.last()?);
    Some(growth_figure(vec![100.0 * (last - first) / first]))
}

fn growth_figure(samples: Vec<f64>) -> Figure {
    Figure::new(GROWTH, Unit::Percent, samples).with_budget(Budget::MemoryGrowth.bound())
}

/// Complete the `figures` of all sessions with the budgeted ones of the soak
/// that no session measured, each without a sample, so a reader of the record
/// sees what is missing.
pub(super) fn complete_soak(figures: &mut Vec<Figure>) {
    let windows = (1..=EDITS / WINDOW).map(|window| {
        Figure::new(completion_figure(window), Unit::Seconds, Vec::new())
            .with_budget(Budget::Typing.bound())
    });
    for figure in windows.chain([growth_figure(Vec::new())]) {
        if !figures.iter().any(|measured| measured.name == figure.name) {
            figures.push(figure);
        }
    }
}

/// Run the shared editing schedule on a validated Java or Kotlin member select.
pub(super) fn soak(
    client: &mut Client,
    opened_uri: &str,
    candidates: &[Site],
    sampler: &Sampler,
    figures: &mut Vec<Figure>,
) -> Result<()> {
    let target = completion_site(client, opened_uri, candidates)?;
    let mut previous_window = Instant::now();
    soak_edits(
        client,
        &target,
        PACE,
        EDITS,
        |window| {
            let at = Instant::now();
            let readings = sampler.samples();
            ensure!(
                readings.iter().any(|sample| sample.at > previous_window),
                "no new RSS sample in window {window}"
            );
            previous_window = at;
            resident_at(&readings, at).ok_or_else(|| anyhow::anyhow!("missing RSS window {window}"))
        },
        figures,
    )
}

struct SoakTarget {
    uri: String,
    position: Pos,
    label: String,
}

/// Kotlin navigation expressions are distinct from imports, packages and
/// comments. Select only inside executable function or lambda bodies.
pub(super) fn kotlin_sites(file: &Path, text: &str) -> Vec<Site> {
    let parse = parse_kotlin(text, ParseMode::Full);
    let root = SyntaxNode::new_root(parse.green().clone());
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_of = |offset: usize| starts.partition_point(|&start| start <= offset) - 1;
    root.descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
            ) && node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                )
            })
        })
        .filter_map(|node| {
            let name = node
                .children()
                .find(|child| child.kind() == SyntaxKind::KT_NAME_REF)?;
            let token = name
                .children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)?;
            let offset = usize::from(token.text_range().start());
            let line = line_of(offset);
            if !node.ancestors().any(|ancestor| {
                matches!(
                    ancestor.kind(),
                    SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
                ) && line_of(usize::from(ancestor.text_range().start())) < line
            }) {
                return None;
            }
            Some(Site {
                file: file.to_path_buf(),
                position: Pos(
                    u32::try_from(line).ok()?,
                    u32::try_from(text[starts[line]..offset].encode_utf16().count()).ok()?,
                ),
                expected: Expected::Label(token.text().to_string()),
            })
        })
        .collect()
}

/// Use Java's facts-derived member selects or Kotlin's syntax-derived sites,
/// checking the expected completion before any measured edit.
fn completion_site(
    client: &mut Client,
    opened_uri: &str,
    candidates: &[Site],
) -> Result<SoakTarget> {
    for site in candidates.iter().take(20) {
        let Expected::Label(label) = &site.expected else {
            continue;
        };
        let uri = super::file_uri(&site.file);
        let opened = uri != opened_uri;
        if opened {
            let text = std::fs::read_to_string(&site.file)?;
            let language = if site.file.extension().is_some_and(|ext| ext == "kt") {
                "kotlin"
            } else {
                "java"
            };
            client.open(&uri, language, &text)?;
        }
        let here = json!({"line": site.position.0, "character": site.position.1});
        let response = client.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": here}),
            REQUEST_TIMEOUT,
        )?;
        if response
            .result
            .as_ref()
            .is_ok_and(|answer| completion_has(answer, label))
        {
            return Ok(SoakTarget {
                uri,
                position: site.position,
                label: label.clone(),
            });
        }
        if opened {
            client.close(&uri)?;
        }
    }
    anyhow::bail!("no validated member-select completion site for the soak")
}

/// Record each completed RSS window immediately and retain completed latency
/// windows even if a later request or memory reading fails.
fn soak_edits(
    client: &mut Client,
    target: &SoakTarget,
    pace: Duration,
    edits: usize,
    mut rss: impl FnMut(usize) -> Result<u64>,
    figures: &mut Vec<Figure>,
) -> Result<()> {
    let started = Instant::now();
    let here = json!({"line": target.position.0, "character": target.position.1});
    let mut samples = vec![Vec::new(); edits / WINDOW];
    let mut flight = InFlight::new(REQUEST_TIMEOUT);
    let result = (|| -> Result<()> {
        for edit in 0..edits {
            let slot = started + pace * edit as u32;
            std::thread::sleep(slot.saturating_duration_since(Instant::now()));
            let (start, end, text) = space_edit(edit, target.position.0);
            let change = json!({"range": {
                "start": {"line": start.0, "character": start.1},
                "end": {"line": end.0, "character": end.1}
            }, "text": text});
            client.change(&target.uri, json!([change]))?;
            if (edit + 1) % COMPLETION_EVERY == 0 {
                flight.send(
                    client,
                    "textDocument/completion",
                    json!({"textDocument": {"uri": target.uri}, "position": here}),
                    edit / WINDOW,
                )?;
            }
            collect_completions(&mut samples, flight.harvest(client), &target.label)?;
            if (edit + 1) % WINDOW == 0 {
                let window = (edit + 1) / WINDOW;
                figures.push(Figure::new(
                    memory_figure(window),
                    Unit::Bytes,
                    vec![rss(window)? as f64],
                ));
            }
        }
        Ok(())
    })();
    let drained = collect_completions(&mut samples, flight.drain(client), &target.label);
    for (window, samples) in samples.iter().enumerate() {
        if samples.len() == WINDOW / COMPLETION_EVERY {
            figures.push(
                Figure::new(
                    completion_figure(window + 1),
                    Unit::Seconds,
                    vec![percentile(samples, 0.95)],
                )
                .with_budget(Budget::Typing.bound()),
            );
        }
    }
    result?;
    drained?;
    ensure!(
        samples
            .iter()
            .all(|samples| samples.len() == WINDOW / COMPLETION_EVERY),
        "missing soak completions"
    );
    Ok(())
}

fn collect_completions(
    samples: &mut [Vec<f64>],
    answers: Vec<(usize, Result<Response>)>,
    label: &str,
) -> Result<()> {
    let mut failure = None;
    for (window, answer) in answers {
        let response = match answer {
            Ok(response) => response,
            Err(error) => {
                failure.get_or_insert(error);
                continue;
            }
        };
        if !(response
            .result
            .as_ref()
            .is_ok_and(|answer| completion_has(answer, label)))
        {
            failure.get_or_insert_with(|| {
                anyhow::anyhow!(
                    "soak completion failed in window {} for {label}: {}",
                    window + 1,
                    match &response.result {
                        Ok(_) => "expected label missing".to_string(),
                        Err(error) => error.to_string(),
                    }
                )
            });
            continue;
        }
        samples[window].push(response.latency().as_secs_f64());
    }
    failure.map_or(Ok(()), Err)
}

/// Evaluate all recorded budgets, emitting the summary before failing CI.
pub(super) fn check(record: &Record, gaps: &Gaps) -> Result<()> {
    let (passed, summary) = evaluate(record, &gaps.failures, &gaps.without_tokens);
    summary::emit(&summary)?;
    ensure!(
        passed,
        "LSP benchmark budget breached or measurement missing"
    );
    Ok(())
}

fn evaluate(record: &Record, failures: &[String], without_tokens: &[String]) -> (bool, String) {
    let mut passed = failures.is_empty() && !record.projects.is_empty();
    let mut summary = String::new();
    let _ = writeln!(
        summary,
        "## LSP budgets\n\n{}\n\nLatency values are milliseconds. Memory growth is percent.\n\n\
         | Project | Scenario | Measured | Limit | Result |\n| --- | --- | ---: | ---: | --- |",
        record.conditions.describe()
    );
    for project in &record.projects {
        let mut row = |name: &str, measured: Option<f64>, limit: f64, over: bool| {
            passed &= !over;
            let measured = measured.map_or_else(|| "missing".to_string(), |v| format!("{v:.2}"));
            let verdict = if over { "FAIL" } else { "PASS" };
            let _ = writeln!(
                summary,
                "| {} | {name} | {measured} | {limit:.2} | {verdict} |",
                project.name
            );
        };
        // `failed` rejects a latency that would pass by its value alone.
        let mut latency = |name: &str, measured: Option<f64>, budget: Bound, failed: bool| {
            row(
                name,
                measured.map(|value| value * 1000.0),
                budget.limit * 1000.0,
                failed || measured.is_none_or(|value| !budget.admits(value)),
            );
        };
        for (name, budget) in [
            ("cold start: syntax answer", super::COLD_START_BUDGET),
            (
                "keystroke: p95 reparse and syntax answer",
                super::KEYSTROKE_BUDGET,
            ),
        ] {
            let measured = project.figure(name).and_then(Figure::stats).map(|s| s.max);
            latency(name, measured, budget, false);
        }
        for &(method, class, _) in sample::METHODS {
            if class == Class::PrivateReferences && project.name.ends_with("(kt)") {
                continue;
            }
            let Some(budget) = report::budget(method, class) else {
                continue;
            };
            let value = project
                .figure(&format!("p95 {method}"))
                .and_then(Figure::stats)
                .map(|s| s.max);
            let errors = project
                .figure(&report::errors_figure(method))
                .and_then(Figure::stats)
                .is_some_and(|s| s.max > 0.0);
            latency(method, value, budget, errors);
            if let Some(limit) = report::hard_limit(method) {
                latency("hover hard limit", value, limit, errors);
            }
        }
        for &(name, budget) in tokens::ROWS {
            if let Some(budget) = budget.filter(|_| !without_tokens.contains(&project.name)) {
                let measured = project
                    .figure(&format!("p95 {name}"))
                    .and_then(Figure::stats)
                    .map(|s| s.max);
                latency(name, measured, budget, false);
            }
        }
        for window in 1..=EDITS / WINDOW {
            let name = completion_figure(window);
            let measured = project.figure(&name).and_then(Figure::stats).map(|s| s.max);
            latency(&name, measured, Budget::Typing.bound(), false);
        }
        // The worst session decides, as for a latency.
        let growth = project
            .figure(GROWTH)
            .and_then(Figure::stats)
            .map(|s| s.max);
        let budget = Budget::MemoryGrowth.bound();
        row(
            "soak RSS growth (%)",
            growth,
            budget.limit,
            growth.is_none_or(|value| !budget.admits(value)),
        );
    }
    for failure in failures {
        let _ = writeln!(summary, "\n- {failure}");
    }
    (passed, summary)
}

#[cfg(test)]
mod tests;
