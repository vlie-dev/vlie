// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The printed report: each row's figures and verdicts.

use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_interactive::lsp::{
    report::{errors_figure, render},
    sample::{FAILED_LOOKUPS, PRIVATE_REFERENCES},
    tokens,
};

fn seconds(name: &str, samples: &[f64]) -> Figure {
    Figure::new(name, Unit::Seconds, samples.to_vec())
}

fn project(name: &str, figures: Vec<Figure>) -> ProjectRecord {
    ProjectRecord {
        language: None,
        invalid_reason: None,
        name: name.to_string(),
        figures,
    }
}

/// The p50 and p95 figures of `method`, one run each.
fn pair(method: &str, p50: f64, p95: f64) -> [Figure; 2] {
    [
        seconds(&format!("p50 {method}"), &[p50]),
        seconds(&format!("p95 {method}"), &[p95]),
    ]
}

/// Hover's p95 between the warm target and the hard limit meets one and misses
/// the other; a method with no hard limit keeps one verdict.
#[test]
fn a_hover_row_gives_a_verdict_against_each_limit() {
    for (p95, hover, definition) in [
        (0.040, "%  within 50ms, within 100ms", "%"),
        (0.050, "%  OVER 50ms, within 100ms", "%"),
        (0.070, "%  OVER 50ms, within 100ms", "%  OVER"),
        (0.100, "%  OVER 50ms, within 100ms", "%  OVER"),
        (0.120, "%  OVER 50ms, OVER 100ms", "%  OVER"),
    ] {
        let figures = ["textDocument/hover", "textDocument/definition"]
            .iter()
            .flat_map(|method| pair(method, 0.010, p95))
            .collect();
        let rows = report_rows(figures);
        assert!(rows[0].ends_with(hover), "{p95}: {rows:?}");
        assert!(rows[1].ends_with(definition), "{p95}: {rows:?}");
    }
}

/// A row shows its class, its budget or that it streams, the fastest run's p50
/// and p95 in milliseconds, and the p95's spread.
#[test]
fn a_method_row_shows_the_fastest_run_and_the_spread() {
    let figures = vec![
        seconds("p50 textDocument/documentSymbol", &[0.004, 0.002]),
        seconds("p95 textDocument/documentSymbol", &[0.015, 0.010]),
        seconds("p50 workspace/symbol", &[1.0]),
        seconds("p95 workspace/symbol", &[2.0]),
        // A p50 without a p95 gives no row.
        seconds("p50 textDocument/hover", &[0.001]),
    ];
    let rows = report_rows(figures);
    let words: Vec<Vec<&str>> = rows
        .iter()
        .map(|row| row.split_whitespace().collect())
        .collect();
    assert_eq!(
        words,
        [
            vec![
                "textDocument/documentSymbol",
                "syntax",
                "20ms",
                "2.0ms",
                "10.0ms",
                "50%"
            ],
            vec![
                "workspace/symbol",
                "workspace",
                "streamed",
                "1000.0ms",
                "2000.0ms",
                "0%"
            ],
        ]
    );
}

/// Each class of request is named in its rows.
#[test]
fn a_row_names_the_class_of_its_method() {
    for (method, class) in [
        ("textDocument/foldingRange", "syntax"),
        ("textDocument/definition", "one document's semantics"),
        ("textDocument/completion", "typing"),
        (PRIVATE_REFERENCES, "private references"),
        ("textDocument/formatting", "formatting"),
        ("textDocument/references", "workspace"),
    ] {
        let rows = report_rows(pair(method, 0.001, 0.001).into());
        assert_eq!(rows.len(), 1, "{method}");
        assert!(rows[0].contains(class), "{method}: {rows:?}");
    }
}

#[test]
fn error_replies_are_summed_over_the_runs() {
    let errors = |samples: &[f64]| {
        Figure::new(
            errors_figure("textDocument/hover"),
            Unit::Count,
            samples.to_vec(),
        )
    };
    let only_failed = report_rows(vec![errors(&[2.0, 3.0])]);
    assert_eq!(only_failed.len(), 1);
    assert!(
        only_failed[0].ends_with("no answer to time  5 error replies, not timed"),
        "{only_failed:?}"
    );

    let mut figures = vec![errors(&[0.0, 1.0])];
    figures.extend(pair("textDocument/hover", 0.001, 0.002));
    let some = report_rows(figures);
    assert!(
        some[0].ends_with("within 100ms  1 error replies, not timed"),
        "{some:?}"
    );

    assert!(report_rows(vec![errors(&[0.0, 0.0])]).is_empty());
}

/// A failed private lookup replaces its row, whatever figures there are.
#[test]
fn failed_lookups_invalidate_the_private_row() {
    for (failed, invalid) in [(0.0, false), (2.0, true)] {
        let mut figures = vec![Figure::new(FAILED_LOOKUPS, Unit::Count, vec![failed])];
        figures.extend(pair(PRIVATE_REFERENCES, 0.001, 0.002));
        figures.extend(pair("textDocument/hover", 0.001, 0.002));
        let rows = report_rows(figures);
        assert_eq!(rows.len(), 2, "{failed}");
        assert_eq!(
            rows[1].ends_with("INVALID: 2 lookups failed, so there is no figure"),
            invalid,
            "{rows:?}"
        );
        assert!(!rows[0].contains("INVALID"), "{rows:?}");
    }
}

/// A cold full request gets a verdict against REQ-1380, its computation one
/// against REQ-8385, and a row with no budget none.
#[test]
fn a_budgeted_token_row_gives_a_verdict() {
    let mut figures: Vec<Figure> = [tokens::FULL_COLD, tokens::COMPUTE_COLD, tokens::FULL_WARM]
        .iter()
        .flat_map(|row| pair(row, 0.004, 0.025))
        .collect();
    figures.push(seconds(&format!("p95 {}", tokens::DELTA_WARM), &[0.001]));
    let rows = report_rows(figures);
    assert_eq!(rows.len(), 3, "a row needs its p50 and p95: {rows:?}");
    assert!(rows[0].ends_with("  within 30ms"), "{rows:?}");
    assert!(rows[1].ends_with("  OVER 20ms"), "{rows:?}");
    assert!(rows[2].ends_with("%  "), "{rows:?}");
    assert!(rows[0].contains(" 4.0ms   25.0ms "), "{rows:?}");
}

/// A latency budget includes its bound; the computation's doesn't.
#[test]
fn a_token_budget_is_judged_at_its_boundary() {
    for (row, p95, verdict) in [
        (tokens::FULL_COLD, 0.030, "within 30ms"),
        (tokens::FULL_COLD, 0.0301, "OVER 30ms"),
        (tokens::COMPUTE_COLD, 0.0199, "within 20ms"),
        (tokens::COMPUTE_COLD, 0.020, "OVER 20ms"),
        (tokens::DELTA_WARM, 0.005, "within 5ms"),
        (tokens::DELTA_WARM, 0.0051, "OVER 5ms"),
    ] {
        let rows = report_rows(pair(row, 0.001, p95).into());
        assert_eq!(rows.len(), 1);
        assert!(rows[0].ends_with(verdict), "{row} at {p95}: {rows:?}");
    }
    let rows = report_rows(pair("textDocument/hover", 0.001, 0.05).into());
    assert!(rows[0].contains("OVER 50ms"));
}

fn rendered(figures: Vec<Figure>) -> String {
    render(&Record {
        kind: "lsp".into(),
        label: "test".into(),
        gated: false,
        conditions: Conditions {
            revision: "abc".into(),
            profile: "dist".into(),
            machine: "linux".into(),
            runner_class: None,
            cpu_model: None,
            jobs: "auto".into(),
            cache: "warm".into(),
            load: None,
        },
        projects: vec![project("probe (java)", figures)],
    })
}

/// Extract the complete rows printed below the report's table heading.
fn report_rows(figures: Vec<Figure>) -> Vec<String> {
    rendered(figures)
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("method"))
        .skip(1)
        .map(str::to_string)
        .collect()
}

/// The report opens with the conditions, then states each measure of a session
/// before the table.
#[test]
fn a_report_states_the_session_figures_before_its_table() {
    let mut figures = vec![
        seconds("cold start: syntax answer", &[0.6, 0.5]),
        seconds("index: time to indexed", &[2.0, 0.4, 0.5]),
        seconds("keystroke: p95 reparse and syntax answer", &[0.002, 0.003]),
        seconds("warm-up: background collection", &[1.0, 1.5]),
    ];
    figures.extend(pair("textDocument/hover", 0.001, 0.002));
    figures.extend(pair(tokens::FULL_WARM, 0.001, 0.002));
    let report = rendered(figures);
    let lines: Vec<&str> = report.lines().collect();
    assert!(
        lines[0].starts_with("revision abc, profile dist"),
        "{report}"
    );
    assert_eq!(
        lines[1..7],
        [
            "",
            "probe (java)",
            "  cold start, syntax answer: 500 ms (spread 20%), within the 1000 ms budget",
            "  index: 2000 ms on the first run, 400 ms warm from the store (spread 25%)",
            "  keystroke, p95 of reparse and syntax answer: 2.0 ms (spread 50%), budget 5 ms",
            "  warm-up after diagnostics: 1000 ms (spread 50%), before the figures below",
        ]
    );
    assert!(lines[7].trim_start().starts_with("method"), "{report}");
    assert!(lines[8].contains("textDocument/hover"), "{report}");
    assert!(lines[9].contains(tokens::FULL_WARM), "{report}");
    assert_eq!(lines.len(), 10, "{report}");
}

#[test]
fn a_report_judges_the_cold_start_and_omits_what_no_run_measured() {
    let over = rendered(vec![seconds("cold start: syntax answer", &[1.5])]);
    assert!(over.contains("OVER the 1000 ms budget"), "{over}");

    let first = rendered(vec![seconds("index: time to indexed", &[2.0])]);
    assert!(
        first.contains("  index: 2000 ms on the first run\n"),
        "{first}"
    );

    // Every session failed: the figures are there without a sample.
    let none = rendered(vec![
        seconds("cold start: syntax answer", &[]),
        seconds("index: time to indexed", &[]),
        seconds("keystroke: p95 reparse and syntax answer", &[]),
        seconds("warm-up: background collection", &[]),
    ]);
    for absent in ["cold start", "index:", "keystroke", "warm-up", "NaN"] {
        assert!(!none.contains(absent), "{absent}: {none}");
    }
}
