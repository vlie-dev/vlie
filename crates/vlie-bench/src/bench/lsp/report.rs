// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The printed report of `bench lsp` and its verdicts.

use super::sample::{FAILED_LOOKUPS, METHODS};
use super::tokens::{self, Budget};
use super::{COLD_START_BUDGET, Class, KEYSTROKE_BUDGET};
use crate::bench::record::{Figure, ProjectRecord, Record, Stats};

/// The methods with a hard limit in seconds beside their class's budget:
/// hover's 100 ms (REQ-1365) beside the warm 50 ms (REQ-1478).
pub(super) const HARD_LIMITS: &[(&str, f64)] = &[("textDocument/hover", 0.100)];

/// The hard limit in seconds `method` has, if any.
pub(super) fn hard_limit(method: &str) -> Option<f64> {
    HARD_LIMITS
        .iter()
        .find_map(|&(limited, limit)| (limited == method).then_some(limit))
}

/// The name of the figure that counts `method`'s error replies in each run.
pub(super) fn errors_figure(method: &str) -> String {
    format!("errors {method}")
}

/// What a method's row says about its p95: `OVER` its class's budget, or,
/// for a method with a hard limit, a verdict against each of the two. The
/// warm target beside a hard limit is met only under it (REQ-1478), and the
/// hard limit up to and including it (REQ-1365).
fn verdict(p95: f64, class: Class, limit: Option<f64>) -> String {
    let budget = class.budget();
    let Some(limit) = limit else {
        return if class.over(p95) { "  OVER" } else { "" }.to_string();
    };
    let word = |over: bool, bound: f64| {
        let word = if over { "OVER" } else { "within" };
        format!("{word} {:.0}ms", bound * 1000.0)
    };
    let budget = budget.map_or(String::new(), |b| format!("{}, ", word(p95 >= b, b)));
    format!("  {budget}{}", word(p95 > limit, limit))
}

/// The report: each method's p50 and p95 against its class's budget.
pub(super) fn print(record: &Record) {
    println!("{}", record.conditions.describe());
    for project in &record.projects {
        println!();
        println!("{}", project.name);
        if let Some(stats) = project
            .figure("cold start: syntax answer")
            .and_then(Figure::stats)
        {
            let verdict = if stats.min <= COLD_START_BUDGET {
                "within"
            } else {
                "OVER"
            };
            println!(
                "  cold start, syntax answer: {:.0} ms (spread {:.0}%), \
                 {verdict} the {:.0} ms budget",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                COLD_START_BUDGET * 1000.0
            );
        }
        if let Some(index) = project.figure("index: time to indexed") {
            let first = index.samples.first().copied().unwrap_or(f64::NAN);
            let warm = Stats::of(index.samples.get(1..).unwrap_or(&[]));
            println!(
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
            println!(
                "  keystroke, p95 of reparse and syntax answer: {:.1} ms (spread {:.0}%), \
                 budget {:.0} ms",
                stats.min * 1000.0,
                stats.spread() * 100.0,
                KEYSTROKE_BUDGET * 1000.0
            );
        }
        if let Some(stats) = project
            .figure("warm-up: background collection")
            .and_then(Figure::stats)
        {
            println!(
                "  warm-up after diagnostics: {:.0} ms (spread {:.0}%), before the figures below",
                stats.min * 1000.0,
                stats.spread() * 100.0
            );
        }
        println!(
            "  {:<34} {:<26} {:>8} {:>8} {:>8} {:>7}",
            "method", "class", "budget", "p50", "p95", "spread"
        );
        for row in method_rows(project).into_iter().chain(token_rows(project)) {
            println!("{row}");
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
        let budget = class.budget();
        rows.push(format!(
            "  {:<34} {:<26} {:>8} {:>6.1}ms {:>6.1}ms {:>6.0}%{}{failed}",
            method,
            class.name(),
            budget.map_or("streamed".to_string(), |b| format!("{:.0}ms", b * 1000.0)),
            p50.min * 1000.0,
            p95.min * 1000.0,
            p95.spread() * 100.0,
            verdict(p95.min, class, hard_limit(method))
        ));
    }
    rows
}

/// A semantic-tokens row's verdict on `p95` seconds. A computation budget
/// is strict, and the protocol latency is only a proxy for it: under the
/// budget proves it met, and anything else proves nothing.
fn token_verdict(p95: f64, budget: Budget) -> String {
    match budget {
        Budget::Latency(limit) => {
            let word = if p95 > limit { "OVER" } else { "within" };
            format!("{word} {:.0}ms", limit * 1000.0)
        }
        Budget::Computation(limit) => {
            let word = if p95 < limit { "met" } else { "unproven" };
            format!(
                "computation under {:.0}ms {word} (protocol proxy)",
                limit * 1000.0
            )
        }
    }
}

/// The report's row for each semantic-tokens request `project` has figures
/// for, with a verdict against each of its budgets.
fn token_rows(project: &ProjectRecord) -> Vec<String> {
    tokens::ROWS
        .iter()
        .filter_map(|&(row, budgets)| {
            let stats = |label: &str| {
                project
                    .figure(&format!("{label} {row}"))
                    .and_then(Figure::stats)
            };
            let (p50, p95) = (stats("p50")?, stats("p95")?);
            let verdicts: Vec<String> = budgets
                .iter()
                .map(|&budget| token_verdict(p95.min, budget))
                .collect();
            Some(format!(
                "  {row:<34} {:<26} {:>8} {:>6.1}ms {:>6.1}ms {:>6.0}%  {}",
                "semantic tokens",
                "",
                p50.min * 1000.0,
                p95.min * 1000.0,
                p95.spread() * 100.0,
                verdicts.join(", ")
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::record::Unit;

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

    /// A cold full request gets a verdict against REQ-1380 and REQ-8385,
    /// and a row with no budget none.
    #[test]
    fn a_cold_full_row_gives_a_verdict_against_each_budget() {
        let figures = [tokens::FULL_COLD, tokens::DELTA_WARM]
            .iter()
            .flat_map(|row| {
                [("p50", 0.004), ("p95", 0.025)].map(|(label, value)| {
                    Figure::new(format!("{label} {row}"), Unit::Seconds, vec![value])
                })
            })
            .collect();
        let rows = token_rows(&ProjectRecord {
            name: "probe (kt)".to_string(),
            figures,
        });
        assert_eq!(rows.len(), 2);
        assert!(
            rows[0].ends_with("  within 30ms, computation under 20ms unproven (protocol proxy)"),
            "{rows:?}"
        );
        assert!(rows[1].ends_with("  OVER 5ms"), "{rows:?}");
    }

    /// A latency budget includes its bound; the computation budget doesn't.
    #[test]
    fn a_token_budget_is_judged_at_its_boundary() {
        assert_eq!(token_verdict(0.030, Budget::Latency(0.030)), "within 30ms");
        assert_eq!(token_verdict(0.0301, Budget::Latency(0.030)), "OVER 30ms");
        assert_eq!(
            token_verdict(0.0199, Budget::Computation(0.020)),
            "computation under 20ms met (protocol proxy)"
        );
        assert_eq!(
            token_verdict(0.020, Budget::Computation(0.020)),
            "computation under 20ms unproven (protocol proxy)"
        );
    }

    /// A hover that only ever failed gets a row that says so and no verdict.
    #[test]
    fn a_hover_that_only_failed_has_no_verdict() {
        let rows = method_rows(&ProjectRecord {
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
