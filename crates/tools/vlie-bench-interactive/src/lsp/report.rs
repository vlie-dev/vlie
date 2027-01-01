// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The printed report of `bench lsp` and its verdicts.

use super::sample::{FAILED_LOOKUPS, METHODS};
use super::tokens;
use super::{COLD_START_BUDGET, Class, KEYSTROKE_BUDGET};
use std::io::Write as _;
use vlie_bench_harness::budgets::Budget;
use vlie_bench_harness::record::{Bound, Figure, ProjectRecord, Record, Stats};

/// The method with a hard limit of its own, 100 ms (REQ-1365), beside a warm
/// target it meets only under 50 ms (REQ-1478).
const HOVER: &str = "textDocument/hover";

/// The hard limit `method` has beside its budget, if any.
pub(super) fn hard_limit(method: &str) -> Option<Bound> {
    (method == HOVER).then_some(Budget::Hover.bound())
}

/// The budget of `method`'s p95: its class's, or hover's warm target.
pub(super) fn budget(method: &str, class: Class) -> Option<Bound> {
    if method == HOVER {
        Some(Budget::WarmHover.bound())
    } else {
        class.budget()
    }
}

/// The name of the figure that counts `method`'s error replies in each run.
pub fn errors_figure(method: &str) -> String {
    format!("errors {method}")
}

/// What a method's row says about its p95: `OVER` its budget, or, for a
/// method with a hard limit, a verdict against each of the two.
fn verdict(p95: f64, budget: Option<Bound>, limit: Option<Bound>) -> String {
    let Some(limit) = limit else {
        let over = budget.is_some_and(|budget| !budget.admits(p95));
        return if over { "  OVER" } else { "" }.to_string();
    };
    let budget = budget.map_or(String::new(), |b| format!("{}, ", judged(p95, b)));
    format!("  {budget}{}", judged(p95, limit))
}

/// The verdict on `p95` seconds against one budget.
pub fn judged(p95: f64, budget: Bound) -> String {
    let word = if budget.admits(p95) { "within" } else { "OVER" };
    format!("{word} {:.0}ms", budget.limit * 1000.0)
}

/// The report: each method's p50 and p95 against its class's budget.
pub(super) fn print(record: &Record) {
    let _ = writeln!(std::io::stdout(), "{}", record.conditions.describe());
    for project in &record.projects {
        let _ = writeln!(std::io::stdout());
        let _ = writeln!(std::io::stdout(), "{}", project.name);
        if let Some(stats) = project
            .figure("cold start: syntax answer")
            .and_then(Figure::stats)
        {
            let verdict = if COLD_START_BUDGET.admits(stats.min) {
                "within"
            } else {
                "OVER"
            };
            let _ = writeln!(
                std::io::stdout(),
                "  cold start, syntax answer: {:.0} ms (spread {:.0}%), \
                 {verdict} the {:.0} ms budget",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                COLD_START_BUDGET.limit * 1000.0
            );
        }
        if let Some(index) = project.figure("index: time to indexed") {
            let first = index.samples.first().copied().unwrap_or(f64::NAN);
            let warm = Stats::of(index.samples.get(1..).unwrap_or(&[]));
            let _ = writeln!(
                std::io::stdout(),
                "  index: {:.0} ms on the first run{}",
                first * 1000.0,
                warm.map_or(String::new(), |w| format!(
                    ", {:.0} ms warm from the store (spread {:.0}%)",
                    w.min * 1000.0,
                    w.spread() * 100.0
                ))
            );
        }
        if let Some(stats) = project
            .figure("keystroke: p95 reparse and syntax answer")
            .and_then(Figure::stats)
        {
            let _ = writeln!(
                std::io::stdout(),
                "  keystroke, p95 of reparse and syntax answer: {:.1} ms (spread {:.0}%), \
                 budget {:.0} ms",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                KEYSTROKE_BUDGET.limit * 1000.0
            );
        }
        if let Some(stats) = project
            .figure("warm-up: background collection")
            .and_then(Figure::stats)
        {
            let _ = writeln!(
                std::io::stdout(),
                "  warm-up after diagnostics: {:.0} ms (spread {:.0}%), before the figures below",
                stats.min * 1000.0,
                stats.spread() * 100.0
            );
        }
        let _ = writeln!(
            std::io::stdout(),
            "  {:<34} {:<26} {:>8} {:>8} {:>8} {:>7}",
            "method",
            "class",
            "budget",
            "p50",
            "p95",
            "spread"
        );
        for row in method_rows(project).into_iter().chain(token_rows(project)) {
            let _ = writeln!(std::io::stdout(), "{row}");
        }
    }
}

/// The report's row for each method `project` has figures or errors for.
pub fn method_rows(project: &ProjectRecord) -> Vec<String> {
    let mut rows = Vec::new();
    for &(method, class, _) in METHODS {
        let stats = |label: &str| {
            project
                .figure(&format!("{label} {method}"))
                .and_then(Figure::stats)
        };
        let errors: f64 = project
            .figure(&errors_figure(method))
            .map_or(0.0, |figure| figure.samples.iter().sum());
        let failed = if errors > 0.0 {
            format!("  {errors:.0} error replies, not timed")
        } else {
            String::new()
        };
        if class == Class::PrivateReferences
            && let Some(lookups) = project
                .figure(FAILED_LOOKUPS)
                .and_then(Figure::stats)
                .filter(|lookups| lookups.min > 0.0)
        {
            rows.push(format!(
                "  {method:<34} INVALID: {:.0} lookups failed, so there is no figure",
                lookups.min
            ));
            continue;
        }
        let (Some(p50), Some(p95)) = (stats("p50"), stats("p95")) else {
            if errors > 0.0 {
                rows.push(format!(
                    "  {method:<34} {:<26} no answer to time{failed}",
                    class.name()
                ));
            }
            continue;
        };
        let budget = budget(method, class);
        rows.push(format!(
            "  {:<34} {:<26} {:>8} {:>6.1}ms {:>6.1}ms {:>6.0}%{}{failed}",
            method,
            class.name(),
            budget.map_or("streamed".to_string(), |b| format!(
                "{:.0}ms",
                b.limit * 1000.0
            )),
            p50.min * 1000.0,
            p95.min * 1000.0,
            p95.spread() * 100.0,
            verdict(p95.min, budget, hard_limit(method))
        ));
    }
    rows
}

/// The report's row for each semantic-tokens request `project` has figures
/// for, with a verdict against its budget.
pub fn token_rows(project: &ProjectRecord) -> Vec<String> {
    tokens::ROWS
        .iter()
        .filter_map(|&(row, budget)| {
            let stats = |label: &str| {
                project
                    .figure(&format!("{label} {row}"))
                    .and_then(Figure::stats)
            };
            let (p50, p95) = (stats("p50")?, stats("p95")?);
            let verdict = budget.map(|budget| judged(p95.min, budget));
            Some(format!(
                "  {row:<34} {:<26} {:>8} {:>6.1}ms {:>6.1}ms {:>6.0}%  {}",
                "semantic tokens",
                "",
                p50.min * 1000.0,
                p95.min * 1000.0,
                p95.spread() * 100.0,
                verdict.unwrap_or_default()
            ))
        })
        .collect()
}
