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
pub(super) fn errors_figure(method: &str) -> String {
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
fn judged(p95: f64, budget: Bound) -> String {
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
fn method_rows(project: &ProjectRecord) -> Vec<String> {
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
fn token_rows(project: &ProjectRecord) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_bench_harness::record::Unit;

    /// Hover's p95 between the warm target and the hard limit meets one and
    /// misses the other; a method with no hard limit keeps one verdict.
    #[test]
    fn a_hover_row_gives_a_verdict_against_each_limit() {
        let row = |p95: f64| {
            let figures = ["textDocument/hover", "textDocument/definition"]
                .iter()
                .flat_map(|method| {
                    [("p50", 0.010), ("p95", p95)].map(|(label, value)| {
                        Figure::new(format!("{label} {method}"), Unit::Seconds, vec![value])
                    })
                })
                .collect();
            method_rows(&ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "probe (java)".to_string(),
                figures,
            })
        };

        let between = row(0.070);
        assert!(
            between[0].ends_with("  OVER 50ms, within 100ms"),
            "{between:?}"
        );
        assert!(between[1].ends_with("  OVER"), "{between:?}");
        let fast = row(0.040);
        assert!(fast[0].ends_with("  within 50ms, within 100ms"), "{fast:?}");
        assert!(fast[1].ends_with('%'), "{fast:?}");
        let slow = row(0.120);
        assert!(slow[0].ends_with("  OVER 50ms, OVER 100ms"), "{slow:?}");
        let at_target = row(0.050);
        assert!(
            at_target[0].ends_with("  OVER 50ms, within 100ms"),
            "{at_target:?}"
        );
        assert!(at_target[1].ends_with('%'), "{at_target:?}");
        let at_limit = row(0.100);
        assert!(
            at_limit[0].ends_with("  OVER 50ms, within 100ms"),
            "{at_limit:?}"
        );
    }

    /// A cold full request gets a verdict against REQ-1380, its computation
    /// one against REQ-8385, and a row with no budget none.
    #[test]
    fn a_budgeted_token_row_gives_a_verdict() {
        let figures = [tokens::FULL_COLD, tokens::COMPUTE_COLD, tokens::FULL_WARM]
            .iter()
            .flat_map(|row| {
                [("p50", 0.004), ("p95", 0.025)].map(|(label, value)| {
                    Figure::new(format!("{label} {row}"), Unit::Seconds, vec![value])
                })
            })
            .collect();
        let rows = token_rows(&ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "probe (kt)".to_string(),
            figures,
        });
        assert_eq!(rows.len(), 3);
        assert!(rows[0].ends_with("  within 30ms"), "{rows:?}");
        assert!(rows[1].ends_with("  OVER 20ms"), "{rows:?}");
        assert!(rows[2].ends_with("%  "), "{rows:?}");
    }

    /// A latency budget includes its bound; the computation's doesn't.
    #[test]
    fn a_token_budget_is_judged_at_its_boundary() {
        let budget = |row: &str| {
            tokens::ROWS
                .iter()
                .find(|(name, _)| *name == row)
                .and_then(|&(_, budget)| budget)
                .unwrap()
        };
        let full = |p95| judged(p95, budget(tokens::FULL_COLD));
        assert_eq!(full(0.030), "within 30ms");
        assert_eq!(full(0.0301), "OVER 30ms");
        let computation = |p95| judged(p95, budget(tokens::COMPUTE_COLD));
        assert_eq!(computation(0.0199), "within 20ms");
        assert_eq!(computation(0.020), "OVER 20ms");
    }

    /// A hover that only ever failed gets a row that says so and no verdict.
    #[test]
    fn a_hover_that_only_failed_has_no_verdict() {
        let rows = method_rows(&ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "probe (kt)".to_string(),
            figures: vec![Figure::new(
                errors_figure("textDocument/hover"),
                Unit::Count,
                vec![2.0, 3.0],
            )],
        });
        assert_eq!(rows.len(), 1);
        assert!(
            rows[0].ends_with("no answer to time  5 error replies, not timed"),
            "{rows:?}"
        );
    }
}
