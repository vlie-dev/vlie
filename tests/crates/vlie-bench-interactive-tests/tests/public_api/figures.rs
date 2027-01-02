// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The figures a project's runs add up to.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;
use vlie_bench_harness::facts::{Facts, schema::Pos};
use vlie_bench_harness::record::{Bound, Figure, ProjectRecord, Unit};
use vlie_bench_interactive::lsp::sample::{FAILED_LOOKUPS, METHODS, PRIVATE_REFERENCES, Sampled};
use vlie_bench_interactive::lsp::{Class, Run, figures, tokens};

/// A session that measured nothing but these figures of its soak.
fn soaked(soak: Vec<Figure>) -> Run {
    Run {
        sampled: Sampled::default(),
        cold_start: 0.0,
        warm_up: 0.0,
        index: 0.0,
        keystrokes: vec![0.0],
        tokens: Vec::new(),
        soak,
        failures: Vec::new(),
    }
}

fn record(runs: &[Run], language: &str, gate: bool) -> ProjectRecord {
    ProjectRecord {
        language: None,
        invalid_reason: None,
        name: "p".to_string(),
        figures: figures(runs, language, gate),
    }
}

fn samples(record: &ProjectRecord, name: &str) -> Option<Vec<f64>> {
    record.figure(name).map(|figure| figure.samples.clone())
}

/// Each run gives one sample of every figure: its session times, the p95 of its
/// keystrokes and the p50 and p95 of each method.
#[test]
fn each_run_gives_one_sample_to_each_figure() {
    let run = |scale: f64| {
        let mut run = soaked(Vec::new());
        run.cold_start = scale;
        run.index = 2.0 * scale;
        run.warm_up = 3.0 * scale;
        run.keystrokes = (1..=25).map(|n| f64::from(n) * scale).collect();
        run.sampled.samples =
            BTreeMap::from([("textDocument/hover", vec![3.0 * scale, scale, 2.0 * scale])]);
        run.sampled.errors = BTreeMap::from([("textDocument/hover", scale as usize)]);
        run
    };
    let record = record(&[run(1.0), run(10.0)], "java", false);
    for (name, expected) in [
        ("cold start: syntax answer", vec![1.0, 10.0]),
        ("index: time to indexed", vec![2.0, 20.0]),
        ("warm-up: background collection", vec![3.0, 30.0]),
        (
            "keystroke: p95 reparse and syntax answer",
            vec![24.0, 240.0],
        ),
        ("p50 textDocument/hover", vec![2.0, 20.0]),
        ("p95 textDocument/hover", vec![3.0, 30.0]),
        ("errors textDocument/hover", vec![1.0, 10.0]),
        ("errors textDocument/definition", vec![0.0, 0.0]),
        // No run timed it, so the figure says it's missing.
        ("p95 textDocument/definition", vec![]),
    ] {
        assert_eq!(samples(&record, name), Some(expected), "{name}");
    }
    assert!(record.figure(FAILED_LOOKUPS).is_none());
    assert!(
        record
            .figures
            .iter()
            .all(|figure| !figure.name.contains("semanticTokens"))
    );
}

/// A record names each budget beside its figure, a session that failed
/// included, so its reader needs no table of budgets to see what is missing.
#[test]
fn a_failed_session_keeps_its_budgeted_figures() {
    let java = record(&[], "java", true);
    for (name, budget) in [
        ("cold start: syntax answer", Bound::at_most(1.0)),
        (
            "keystroke: p95 reparse and syntax answer",
            Bound::at_most(0.005),
        ),
        ("p95 textDocument/hover", Bound::below(0.050)),
        ("p95 textDocument/definition", Bound::at_most(0.050)),
        ("p95 textDocument/references (private)", Bound::below(0.020)),
        ("errors textDocument/hover", Bound::at_most(0.0)),
        ("soak completion p95 window 1", Bound::at_most(0.050)),
        ("soak completion p95 window 10", Bound::at_most(0.050)),
        ("soak RSS growth", Bound::at_most(10.0)),
    ] {
        let figure = java.figure(name).unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(figure.budget, Some(budget), "{name}");
        assert!(!figure.meets_budget(), "{name}");
    }
    for name in [
        "p50 textDocument/hover",
        "p95 workspace/symbol",
        "errors workspace/symbol",
        "index: time to indexed",
    ] {
        assert_eq!(java.figure(name).unwrap().budget, None, "{name}");
    }
    // No Kotlin file is asked for private references, so none is missing.
    let kotlin = record(&[], "kt", true);
    assert!(
        kotlin
            .figure(&format!("p95 {PRIVATE_REFERENCES}"))
            .is_none()
    );
}

/// The private-symbol request asks only where the measured file uses a private
/// member or a local, against 20 ms (REQ-3900).
#[test]
fn a_private_symbol_position_comes_from_the_facts_in_the_20_ms_class() {
    let decl = |file: &str, kind: &str, name: &str, line: u32, access: &str| {
        json!({"k": "decl", "file": file, "kind": kind, "name": name, "owner": "p.A",
            "sym": name, "name_range": [line, 4, line, 5], "range": [line, 0, line, 9],
            "access": access, "static": false, "top": false})
    };
    let used = |file: &str, kind: &str, name: &str, line: u32| {
        json!({"k": "ref", "file": file, "range": [line, 8, line, 9], "name": name,
            "sym": name, "target_kind": kind, "target_file": file, "origin": "project",
            "qualified": false, "ctx": "other"})
    };
    let lines = [
        decl("A.java", "field", "hidden", 1, "private"),
        decl("A.java", "method", "shown", 2, "public"),
        decl("A.java", "local", "x", 3, "package"),
        decl("B.java", "field", "other", 1, "private"),
        used("A.java", "method", "shown", 5),
        used("A.java", "field", "hidden", 6),
        used("A.java", "local", "x", 7),
        used("B.java", "field", "other", 8),
        json!({"k": "summary", "project": "p", "jdk": "25", "files": 2, "errors": 0,
            "compilations": 1, "unresolved": 0, "max_unresolved": 0}),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let facts = Facts::parse(Path::new("/p"), &text).unwrap();

    let chosen = facts.private_symbol_positions(Path::new("/p/A.java"), 20);
    assert_eq!(chosen, [Pos(6, 8), Pos(7, 8)]);
    let class = METHODS
        .iter()
        .find(|(name, _, _)| *name == PRIVATE_REFERENCES)
        .map(|&(_, class, _)| class)
        .unwrap();
    assert_eq!(class.budget(), Some(Bound::below(0.020)));
}

/// One lookup that errs, finds nothing or answers elsewhere leaves the record
/// with its count and no private-references latency (REQ-3900).
#[test]
fn a_failed_private_lookup_leaves_no_private_latency_in_the_record() {
    let uri = "file:///p/A.java";
    let here = json!({"line": 6, "character": 8});
    let good = Ok(json!([{"uri": uri, "range": {
        "start": {"line": 6, "character": 8}, "end": {"line": 6, "character": 9}}}]));
    let bad = Ok(json!([]));
    for (answers, failed) in [
        (vec![&good, &good], 0.0),
        (vec![&good, &bad], 1.0),
        (vec![&bad, &bad], 2.0),
    ] {
        let runs: Vec<Run> = answers
            .iter()
            .map(|answer| {
                let mut run = soaked(Vec::new());
                let request = (PRIVATE_REFERENCES, Class::PrivateReferences);
                run.sampled.keep(request, 0.001, answer, uri, &here);
                run
            })
            .collect();
        let record = record(&runs, "java", false);
        assert_eq!(samples(&record, FAILED_LOOKUPS), Some(vec![failed]));
        assert_eq!(
            record.figure(FAILED_LOOKUPS).unwrap().budget,
            Some(Bound::at_most(0.0))
        );
        for label in ["p50", "p95"] {
            let name = format!("{label} {PRIVATE_REFERENCES}");
            assert_eq!(record.figure(&name).is_some(), failed == 0.0, "{name}");
        }
    }
}

/// Each semantic-tokens row gets its own p50 and p95 in every run that sampled
/// it, and a row with no sample gets no figure.
#[test]
fn token_samples_aggregate_per_row_and_run() {
    let run = |scale: f64| {
        let mut run = soaked(Vec::new());
        run.tokens = [3.0, 1.0, 2.0]
            .iter()
            .flat_map(|took| {
                [
                    (tokens::FULL_COLD, took * scale),
                    (tokens::DELTA_WARM, took * scale / 10.0),
                ]
            })
            .collect();
        run
    };
    let record = record(&[run(1.0), soaked(Vec::new()), run(10.0)], "java", false);
    let row = |label: &str, row: &str| samples(&record, &format!("{label} {row}"));

    assert_eq!(row("p50", tokens::FULL_COLD), Some(vec![2.0, 20.0]));
    assert_eq!(row("p95", tokens::FULL_COLD), Some(vec![3.0, 30.0]));
    assert_eq!(row("p50", tokens::DELTA_WARM), Some(vec![0.2, 2.0]));
    for &(name, _) in tokens::ROWS {
        let sampled = name == tokens::FULL_COLD || name == tokens::DELTA_WARM;
        assert_eq!(row("p95", name).is_some(), sampled, "{name}");
    }
}

/// The RSS windows of a soak that starts at `first` bytes and ends at `last`.
fn windows(first: f64, last: f64) -> Vec<Figure> {
    (1..=10)
        .map(|window| {
            let rss = if window == 10 { last } else { first };
            Figure::new(format!("soak RSS window {window}"), Unit::Bytes, vec![rss])
        })
        .collect()
}

/// A soak that stopped early keeps the windows it finished, and the record says
/// which ones and which growth are missing. A run without a gate has no soak to
/// miss.
#[test]
fn a_partial_soak_keeps_its_budgeted_figures() {
    let run = soaked(vec![
        Figure::new("soak RSS window 1", Unit::Bytes, vec![1_000.0]),
        Figure::new("soak completion p95 window 1", Unit::Seconds, vec![0.01])
            .with_budget(Bound::at_most(0.050)),
    ]);
    for language in ["java", "kt"] {
        let figures = figures(std::slice::from_ref(&run), language, true);
        let soak: Vec<_> = figures
            .iter()
            .filter(|figure| figure.name.starts_with("soak ") && figure.budget.is_some())
            .map(|figure| (figure.name.as_str(), figure.meets_budget()))
            .collect();
        assert_eq!(soak.len(), 11, "{soak:?}");
        assert_eq!(soak[0], ("soak completion p95 window 1", true));
        assert_eq!(soak[1], ("soak completion p95 window 2", false));
        assert_eq!(soak[10], ("soak RSS growth", false));
    }
    let ungated = figures(&[], "java", false);
    assert!(
        ungated
            .iter()
            .all(|figure| !figure.name.starts_with("soak "))
    );
}

/// Each session's growth is a sample of its own, and the windows of a session
/// that stopped early take no part in that of another one.
#[test]
fn soak_growth_is_measured_in_each_session() {
    let complete = |first: f64, last: f64| soaked(windows(first, last));
    let partial = || soaked(windows(100.0, 100.0)[..3].to_vec());
    for (runs, expected) in [
        (
            vec![complete(1_000.0, 1_050.0), complete(2_000.0, 2_400.0)],
            vec![5.0, 20.0],
        ),
        (vec![partial(), complete(1_000.0, 1_050.0)], vec![5.0]),
        (vec![complete(1_000.0, 1_050.0), partial()], vec![5.0]),
        (vec![partial(), partial()], vec![]),
    ] {
        let record = record(&runs, "java", true);
        let growth: Vec<_> = record
            .figures
            .iter()
            .filter(|figure| figure.name == "soak RSS growth")
            .collect();
        assert_eq!(growth.len(), 1);
        assert_eq!(growth[0].samples, expected);
        assert_eq!(growth[0].budget, Some(Bound::at_most(10.0)));
        // Every window that a session finished stays in the record.
        assert_eq!(
            record.figure("soak RSS window 1").unwrap().samples.len(),
            runs.len()
        );
    }
}
