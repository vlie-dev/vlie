// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The soak, its memory figures, and the gate's verdict.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use vlie_bench_harness::facts::positions::{Expected, Site};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::record::{Bound, Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_harness::soak::{EDITS, GROWTH, WINDOW, growth_figure};
use vlie_bench_interactive::lsp::{
    completion_site, file_uri,
    gate::{SoakTarget, evaluate, growth, memory_figure, soak_edits},
    report, sample, tokens,
};

use super::scripted::{HANG_UP, answering, client, response};

fn conditions() -> Conditions {
    Conditions {
        revision: "abc".into(),
        profile: "release".into(),
        machine: "linux".into(),
        runner_class: None,
        cpu_model: None,
        jobs: "auto".into(),
        cache: "warm".into(),
        load: None,
    }
}

fn seconds(name: String, value: f64) -> Figure {
    Figure::new(name, Unit::Seconds, vec![value])
}

/// A record in which every budgeted figure passes, with a last soak window of
/// `last` bytes after windows of 1,000.
fn record(last: f64) -> Record {
    let mut figures = vec![
        seconds("cold start: syntax answer".into(), 0.1),
        seconds("keystroke: p95 reparse and syntax answer".into(), 0.001),
    ];
    for &(method, class, _) in sample::METHODS {
        if class.budget().is_some() {
            figures.push(seconds(format!("p95 {method}"), 0.001));
        }
    }
    for &(name, budget) in tokens::ROWS {
        if budget.is_some() {
            figures.push(seconds(format!("p95 {name}"), 0.001));
        }
    }
    for window in 1..=EDITS / WINDOW {
        figures.push(seconds(
            format!("soak completion p95 window {window}"),
            0.001,
        ));
        let rss = if window == EDITS / WINDOW {
            last
        } else {
            1000.0
        };
        figures.push(Figure::new(memory_figure(window), Unit::Bytes, vec![rss]));
    }
    figures.extend(growth(&figures));
    Record {
        kind: "lsp-gate".into(),
        label: "test".into(),
        gated: true,
        conditions: conditions(),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "test (java)".into(),
            figures,
        }],
    }
}

/// [`record`] with the figure `name` holding `samples`, or without it.
fn with(name: &str, samples: Option<&[f64]>) -> Record {
    let mut record = record(1000.0);
    let figures = &mut record.projects[0].figures;
    let at = figures.iter().position(|figure| figure.name == name);
    match (samples, at) {
        (Some(samples), Some(at)) => figures[at].samples = samples.to_vec(),
        (Some(samples), None) => {
            figures.push(Figure::new(name, Unit::Count, samples.to_vec()));
        }
        (None, Some(at)) => {
            figures.remove(at);
        }
        (None, None) => panic!("no figure {name}"),
    }
    record
}

fn passes(record: &Record) -> bool {
    evaluate(record, &[], &[], false).0
}

#[test]
fn a_record_within_every_budget_passes() {
    let (passed, summary) = evaluate(&record(1000.0), &[], &[], false);
    assert!(passed, "{summary}");
    assert!(
        summary.contains("Latency values are milliseconds"),
        "{summary}"
    );
    assert!(
        summary.contains("| test (java) | textDocument/hover | 1.00 | 50.00 | PASS |"),
        "{summary}"
    );
    assert!(
        summary.contains("| test (java) | hover hard limit | 1.00 | 100.00 | PASS |"),
        "{summary}"
    );
    assert!(!summary.contains("workspace/symbol"), "{summary}");
    assert!(
        !summary.contains("| textDocument/references |"),
        "{summary}"
    );
}

/// Each row is judged at its own bound, and a row without a figure fails.
#[test]
fn each_row_is_judged_at_its_bound() {
    let private = "p95 textDocument/references (private)";
    let compute = format!("p95 {}", tokens::COMPUTE_COLD);
    let delta = format!("p95 {}", tokens::DELTA_WARM);
    for (name, value, pass) in [
        ("cold start: syntax answer", 1.0, true),
        ("cold start: syntax answer", 1.001, false),
        ("keystroke: p95 reparse and syntax answer", 0.005, true),
        ("keystroke: p95 reparse and syntax answer", 0.0051, false),
        ("p95 textDocument/formatting", 0.099, true),
        ("p95 textDocument/formatting", 0.100, false),
        ("p95 textDocument/hover", 0.049, true),
        ("p95 textDocument/hover", 0.050, false),
        ("p95 textDocument/definition", 0.050, true),
        (private, 0.019_999, true),
        (private, 0.020, false),
        (&compute, 0.019_999, true),
        (&compute, 0.020, false),
        (&delta, 0.005, true),
        (&delta, 0.006, false),
        ("soak completion p95 window 10", 0.050, true),
        ("soak completion p95 window 10", 0.051, false),
    ] {
        assert_eq!(
            passes(&with(name, Some(&[value]))),
            pass,
            "{name} at {value}"
        );
        assert!(!passes(&with(name, None)), "{name} missing");
    }
}

/// The slowest run decides a latency.
#[test]
fn the_worst_sample_decides() {
    let name = "cold start: syntax answer";
    assert!(!passes(&with(name, Some(&[0.1, 1.5, 0.1]))));
    assert!(passes(&with(name, Some(&[0.1, 0.9]))));
}

/// An error reply fails its method though the timed answers are fast, on both
/// of hover's rows.
#[test]
fn an_error_reply_fails_its_method() {
    for (errors, pass) in [(0.0, true), (1.0, false)] {
        let name = report::errors_figure("textDocument/hover");
        let (passed, summary) = evaluate(&with(&name, Some(&[errors])), &[], &[], false);
        assert_eq!(passed, pass, "{summary}");
        let verdict = if pass { "PASS" } else { "FAIL" };
        for row in [
            "textDocument/hover | 1.00 | 50.00",
            "hover hard limit | 1.00 | 100.00",
        ] {
            assert!(
                summary.contains(&format!("{row} | {verdict} |")),
                "{summary}"
            );
        }
    }
}

/// No private symbol is asked of a Kotlin file, so its missing figure fails
/// nothing there.
#[test]
fn only_a_java_file_owes_private_references() {
    let mut record = with("p95 textDocument/references (private)", None);
    assert!(!passes(&record));
    record.projects[0].name = "test (kt)".into();
    let (passed, summary) = evaluate(&record, &[], &[], false);
    assert!(passed, "{summary}");
    assert!(!summary.contains("(private)"), "{summary}");
}

#[test]
fn a_failure_or_an_empty_record_fails_the_gate() {
    let failures = ["x (java): soak: gone".to_string()];
    let (passed, summary) = evaluate(&record(1000.0), &failures, &[], false);
    assert!(!passed);
    assert!(summary.ends_with("\n- x (java): soak: gone\n"), "{summary}");

    let mut empty = record(1000.0);
    empty.projects.clear();
    assert!(!passes(&empty));
    assert!(!evaluate(&empty, &[], &[], true).0);
}

/// A correctness run judges that each request answered and that memory held,
/// whatever the latencies.
#[test]
fn checks_only_keeps_correctness_and_memory_independent_of_latency() {
    let mut measured = record(1000.0);
    for figure in &mut measured.projects[0].figures {
        if figure.unit == Unit::Seconds {
            figure.samples = vec![1000.0];
        }
    }
    assert!(!passes(&measured));
    let (passed, summary) = evaluate(&measured, &[], &[], true);
    assert!(passed, "{summary}");
    assert!(
        summary.contains("A request row counts failures"),
        "{summary}"
    );
    assert!(
        summary.contains("| textDocument/hover | 0.00 | 0.00 | PASS |"),
        "{summary}"
    );
    assert!(!summary.contains("hover hard limit"), "{summary}");

    let mut missing = measured.clone();
    missing.projects[0]
        .figures
        .retain(|f| f.name != "cold start: syntax answer");
    let (passed, summary) = evaluate(&missing, &[], &[], true);
    assert!(!passed);
    assert!(
        summary.contains("| cold start: syntax answer | missing | 0.00 | FAIL |"),
        "{summary}"
    );

    let mut failed = measured.clone();
    failed.projects[0].figures.push(Figure::new(
        report::errors_figure("textDocument/hover"),
        Unit::Count,
        vec![1.0],
    ));
    let (passed, summary) = evaluate(&failed, &[], &[], true);
    assert!(!passed);
    assert!(
        summary.contains("| textDocument/hover | 1.00 | 0.00 | FAIL |"),
        "{summary}"
    );

    assert!(!evaluate(&measured, &["wrong answer".into()], &[], true).0);
    assert!(!evaluate(&record(1200.0), &[], &[], true).0);
    measured.retain_checks();
    assert!(
        measured.projects[0]
            .figures
            .iter()
            .all(|f| f.unit != Unit::Seconds)
    );
    assert!(measured.projects[0].figure(GROWTH).is_some());
}

/// The gate reads the growth that the record has, and the session with the
/// largest one decides (REQ-4014).
#[test]
fn nightly_gate_judges_the_recorded_growth_of_every_session() {
    for (samples, measured, verdict) in [
        (&[2.0, 10.0][..], "10.00", "PASS"),
        (&[2.0, 12.0, 3.0], "12.00", "FAIL"),
        (&[], "missing", "FAIL"),
    ] {
        let mut record = record(1000.0);
        let figures = &mut record.projects[0].figures;
        figures.retain(|figure| figure.name != GROWTH);
        figures.push(growth_figure(samples.to_vec()));
        let (passed, summary) = evaluate(&record, &[], &[], false);
        assert_eq!(passed, verdict == "PASS", "{samples:?}");
        let row = format!("| soak RSS growth (%) | {measured} | 10.00 | {verdict} |");
        assert!(summary.contains(&row), "{summary}");
    }
    assert!(passes(&record(1100.0)));
    assert!(!passes(&record(1200.0)));
}

#[test]
fn nightly_gate_omits_only_ineligible_token_rows() {
    let mut measured = record(1000.0);
    let project = &mut measured.projects[0];
    project.figures.retain(|figure| {
        !tokens::ROWS
            .iter()
            .any(|(name, _)| figure.name == format!("p95 {name}"))
    });
    let ineligible = vec![project.name.clone()];
    let (passed, summary) = evaluate(&measured, &[], &ineligible, false);
    assert!(passed);
    for (name, _) in tokens::ROWS {
        assert!(!summary.contains(name), "{name}");
    }
    let (passed, summary) = evaluate(&measured, &[], &["another (java)".into()], false);
    assert!(!passed);
    for (name, budget) in tokens::ROWS {
        if budget.is_some() {
            assert!(summary.contains(&format!("| {name} | missing |")), "{name}");
        }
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

/// The soak's growth is the last window's share over the first, and a window
/// that is missing or empty leaves none.
#[test]
fn soak_growth_compares_the_last_window_with_the_first() {
    for (first, last, percent, met) in [
        (1_000.0, 1_100.0, 10.0, true),
        (1_000.0, 1_101.0, 10.1, false),
        (1_000.0, 900.0, -10.0, true),
        (2_000.0, 2_000.0, 0.0, true),
    ] {
        let growth = growth(&windows(first, last)).unwrap();
        assert_eq!(growth.name, "soak RSS growth");
        assert_eq!(growth.unit, Unit::Percent);
        let measured = growth.measured().unwrap();
        assert!((measured - percent).abs() < 1e-9, "{first} to {last}");
        assert_eq!(growth.budget, Some(Bound::at_most(10.0)));
        assert_eq!(growth.meets_budget(), met, "{first} to {last}");
    }
    let mut missing = windows(1_000.0, 1_000.0);
    missing.remove(4);
    assert_eq!(growth(&missing), None);
    assert_eq!(growth(&windows(0.0, 1_000.0)), None);
    let mut unread = windows(1_000.0, 1_000.0);
    unread[9].samples.clear();
    assert_eq!(growth(&unread), None);
}

fn target() -> SoakTarget {
    SoakTarget {
        uri: "file:///A.java".into(),
        position: Pos(3, 10),
        label: "length".into(),
    }
}

/// Every tenth edit asks for completion at the site, and every 500th reads the
/// window's memory.
#[test]
fn a_full_soak_records_every_window() {
    let (mut client, log) = answering(|_| Ok(json!([{"label": "length"}])));
    client
        .open(&target().uri, "java", "value.length()")
        .unwrap();
    let mut figures = Vec::new();
    soak_edits(
        &mut client,
        &target(),
        Duration::ZERO,
        EDITS,
        |window| Ok(if window == 10 { 1200 } else { 1000 }),
        &mut figures,
        false,
    )
    .unwrap();
    assert_eq!(log.params("textDocument/didChange").len(), 5000);
    let asked = log.params("textDocument/completion");
    assert_eq!(asked.len(), 500);
    assert_eq!(asked[0]["position"], json!({"line": 3, "character": 10}));
    let first = &log.params("textDocument/didChange")[0]["contentChanges"][0];
    assert_eq!(first["range"]["start"], json!({"line": 3, "character": 0}));

    assert_eq!(figures.len(), 20);
    for window in 1..=10 {
        let memory = figures
            .iter()
            .find(|f| f.name == memory_figure(window))
            .unwrap();
        let rss = if window == 10 { 1200.0 } else { 1000.0 };
        assert_eq!(memory.samples, [rss], "window {window}");
        let name = format!("soak completion p95 window {window}");
        let latency = figures.iter().find(|f| f.name == name).unwrap();
        assert_eq!(latency.budget, Some(Bound::at_most(0.050)), "{name}");
    }
    assert_eq!(growth(&figures).unwrap().samples, [20.0]);
}

#[test]
fn a_checks_only_soak_marks_completions_without_a_time() {
    let (mut client, _log) = answering(|_| Ok(json!([{"label": "length"}])));
    client
        .open(&target().uri, "java", "value.length()")
        .unwrap();
    let mut figures = Vec::new();
    soak_edits(
        &mut client,
        &target(),
        Duration::ZERO,
        WINDOW,
        |_| Ok(1000),
        &mut figures,
        true,
    )
    .unwrap();
    let name = "soak completion p95 window 1";
    let latency = figures.iter().find(|f| f.name == name).unwrap();
    assert_eq!(latency.samples, [0.0]);
}

#[test]
fn a_failed_soak_retains_finished_windows() {
    let (mut client, _log) = answering(|_| Ok(json!([{"label": "length"}])));
    client
        .open(&target().uri, "java", "value.length()")
        .unwrap();
    let mut figures = Vec::new();
    let error = soak_edits(
        &mut client,
        &target(),
        Duration::ZERO,
        WINDOW * 2,
        |window| {
            if window == 1 {
                Ok(1000)
            } else {
                anyhow::bail!("injected missing RSS")
            }
        },
        &mut figures,
        false,
    )
    .unwrap_err();
    assert!(error.to_string().contains("injected"), "{error}");
    let names: Vec<&str> = figures.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "soak RSS window 1",
            "soak completion p95 window 1",
            "soak completion p95 window 2",
        ]
    );
}

/// A window that lacks a completion has no latency figure, and the soak fails.
#[test]
fn an_unanswered_completion_leaves_its_window_without_a_figure() {
    let mut asked = 0;
    let (mut client, _log) = client(move |message| {
        if message.get("id").is_none() {
            return Vec::new();
        }
        asked += 1;
        if asked == 50 {
            return vec![HANG_UP];
        }
        vec![response(message, Ok(json!([{"label": "length"}])))]
    });
    client
        .open(&target().uri, "java", "value.length()")
        .unwrap();
    let mut figures = Vec::new();
    let result = soak_edits(
        &mut client,
        &target(),
        Duration::ZERO,
        WINDOW,
        |_| Ok(1000),
        &mut figures,
        false,
    );
    assert!(result.is_err());
    assert!(
        figures.iter().all(|f| f.unit != Unit::Seconds),
        "{figures:?}"
    );
}

/// A soak that doesn't end with a window has completions no window counts.
#[test]
fn a_soak_of_a_partial_window_is_refused() {
    for edits in [10, WINDOW + 10] {
        let (mut client, log) = answering(|_| Ok(json!([])));
        client
            .open(&target().uri, "java", "value.length()")
            .unwrap();
        let error = soak_edits(
            &mut client,
            &target(),
            Duration::ZERO,
            edits,
            |_| Ok(1),
            &mut Vec::new(),
            false,
        )
        .unwrap_err();
        assert!(error.to_string().contains("window of 500"), "{error}");
        assert!(log.params("textDocument/didChange").is_empty(), "{edits}");
    }
}

fn site(file: &Path, line: u32, label: Option<&str>) -> Site {
    Site {
        file: file.to_path_buf(),
        position: Pos(line, 4),
        expected: label.map_or(Expected::Empty, |label| Expected::Label(label.to_string())),
    }
}

/// The target is the first site whose completion holds its label. A file the
/// search opened for a rejected site is closed again, and the session's own
/// file never is.
#[test]
fn the_completion_target_is_the_first_site_that_answers() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "text").unwrap();
        path
    };
    let (own, java, kotlin) = (file("Own.java"), file("Other.java"), file("Third.kt"));
    let (mut client, log) = answering(|request| {
        let position = &request["params"]["position"];
        match position["line"].as_u64() {
            Some(1) => Err(json!({"code": -32603})),
            Some(4) => Ok(json!([{"label": "found"}])),
            _ => Ok(json!([])),
        }
    });
    let sites = [
        site(&java, 0, None),
        site(&own, 1, Some("found")),
        site(&java, 2, Some("found")),
        site(&kotlin, 4, Some("found")),
        site(&own, 4, Some("found")),
    ];
    let target = completion_site(&mut client, &file_uri(&own), &sites).unwrap();
    assert_eq!(
        (target.uri, target.position, target.label.as_str()),
        (file_uri(&kotlin), Pos(4, 4), "found")
    );
    assert_eq!(
        log.methods(),
        [
            "completion",
            "didOpen",
            "completion",
            "didClose",
            "didOpen",
            "completion"
        ]
    );
    let opened: Vec<Value> = log
        .params("textDocument/didOpen")
        .iter()
        .map(|params| params["textDocument"]["languageId"].clone())
        .collect();
    assert_eq!(opened, ["java", "kotlin"]);
}

/// Only the first twenty sites are tried.
#[test]
fn a_search_past_twenty_sites_finds_no_target() {
    let own = PathBuf::from("/nowhere/Own.java");
    for (rejected, found) in [(19, true), (20, false)] {
        let (mut client, log) = answering(|request| {
            let line = request["params"]["position"]["line"].as_u64();
            Ok(if line == Some(100) {
                json!([{"label": "x"}])
            } else {
                json!([])
            })
        });
        let mut sites: Vec<Site> = (0..rejected)
            .map(|line| site(&own, line, Some("x")))
            .collect();
        sites.push(site(&own, 100, Some("x")));
        let target = completion_site(&mut client, &file_uri(&own), &sites);
        assert_eq!(target.is_ok(), found, "after {rejected}");
        assert_eq!(log.methods().len(), 20, "after {rejected}");
    }
}
