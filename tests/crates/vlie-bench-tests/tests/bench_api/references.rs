// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};
use vlie_bench::bench::references::{
    INTERRUPTED, Project, Timing, answered, budgets, check_answer, check_budgets, is_interrupted,
    is_reference, location, project_sources, render_summary, render_summary_mode, session_figures,
    validate, with_budgets, workloads,
};
use vlie_bench_harness::lsp_client::{Message, Response};
use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};

fn check(name: &str, reference: bool, figures: &[Figure]) -> Result<()> {
    check_budgets(&budgets(name, reference), figures)
}

#[test]
fn reference_gate_rejects_missing_interrupted_and_over_budget_answers() {
    for (name, bound) in [("packageOnly", 0.050), ("value", 0.200)] {
        let figures = |time, interruptions| {
            [
                Figure::new("p95 repeated complete", Unit::Seconds, vec![time]),
                Figure::new(INTERRUPTED, Unit::Count, vec![interruptions]),
            ]
        };
        assert!(check(name, false, &figures(bound - 0.001, 0.0)).is_ok());
        assert!(check(name, false, &figures(bound, 0.0)).is_err());
        assert!(check(name, false, &figures(bound - 0.001, 1.0)).is_err());
        assert!(check(name, false, &figures(bound, 0.0)[1..]).is_err());
    }
}

#[test]
fn mixed_cold_public_gate_requires_a_complete_answer_under_five_seconds() {
    let mut figures = vec![
        Figure::new("p95 repeated complete", Unit::Seconds, vec![0.010]),
        Figure::new(INTERRUPTED, Unit::Count, vec![0.0]),
    ];
    assert!(check("value", true, &figures).is_err());
    figures.push(Figure::new("first complete", Unit::Seconds, vec![4.999]));
    assert!(check("value", true, &figures).is_ok());
    figures[2].samples[0] = 5.0;
    assert!(check("value", true, &figures).is_err());
}

/// The summary names each figure with its limit, a breach and a search
/// that gave no answer, and the record keeps the same budgets.
#[test]
fn the_summary_shows_every_search_with_its_limits() {
    let figures = |p95| {
        vec![
            Figure::new("first complete", Unit::Seconds, vec![1.5]),
            Figure::new("p50 repeated complete", Unit::Seconds, vec![0.008]),
            Figure::new("p95 repeated complete", Unit::Seconds, vec![p95]),
            Figure::new("edited complete", Unit::Seconds, vec![0.03]),
            Figure::new(INTERRUPTED, Unit::Count, vec![0.0]),
        ]
    };
    let project = |name: &str, figures, invalid_reason| ProjectRecord {
        language: None,
        invalid_reason,
        name: name.into(),
        figures,
    };
    let mut record = Record {
        kind: "references".into(),
        label: "test".into(),
        gated: true,
        conditions: Conditions::current("release", None, true),
        projects: vec![
            project(
                "mixed",
                with_budgets(figures(0.012), &budgets("value", true)),
                None,
            ),
            project(
                "slow",
                with_budgets(figures(0.05), &budgets("packageOnly", false)),
                None,
            ),
            project("broken", vec![], Some("no answer".into())),
        ],
    };
    let summary = render_summary(&record, &["broken: no answer".into()]);
    assert_eq!(
        summary,
        format!(
            "## Reference search\n\n{}\n\n\
             | Project | First answer | Repeated p50 | Repeated p95 | After an edit \
             | Interrupted | Result |\n\
             | --- | ---: | ---: | ---: | ---: | ---: | --- |\n\
             | mixed | 1500.000 ms (limit < 5000.000 ms) | 8.000 ms \
             | 12.000 ms (limit < 200.000 ms) | 30.000 ms | 0 (limit 0) | PASS |\n\
             | slow | 1500.000 ms | 8.000 ms | 50.000 ms (limit < 50.000 ms) | 30.000 ms \
             | 0 (limit 0) | FAIL |\n\
             | broken | missing | missing | missing | missing | missing | FAIL |\n\n\
             - broken: no answer\n",
            record.conditions.describe()
        )
    );
    record.gated = false;
    assert!(render_summary(&record, &[]).contains("This run doesn't enforce the limits."));
}

#[test]
fn the_gate_needs_three_files_and_the_fixed_mixed_size() {
    for (files, gate, valid) in [
        (2, false, false),
        (3, false, true),
        (3, true, false),
        (2_000, true, true),
        (2_001, true, false),
        (2_001, false, true),
    ] {
        assert_eq!(
            validate(files, gate).is_ok(),
            valid,
            "{files} files, gate {gate}"
        );
    }
}

#[test]
fn only_java_searches_a_package_name_and_only_the_full_mixed_project_is_cold_gated() {
    let listed: Vec<(&str, usize, Vec<&str>)> = workloads(500)
        .into_iter()
        .map(|(project, files, names)| (project.name(), files, names.to_vec()))
        .collect();
    assert_eq!(
        listed,
        [
            ("Java", 64, vec!["rareMarker", "value", "packageOnly"]),
            ("Kotlin", 64, vec!["rareMarker", "value"]),
            ("mixed", 500, vec!["rareMarker", "value"]),
        ]
    );
    assert!(is_reference(Project::Mixed, 2_000));
    assert!(!is_reference(Project::Mixed, 64));
    assert!(!is_reference(Project::Java, 2_000));
    assert!(
        budgets("rareMarker", true)
            .iter()
            .all(|(name, _)| *name == INTERRUPTED)
    );
}

#[test]
fn a_generated_project_declares_once_calls_twice_and_repeats_the_common_name() {
    for (project, extensions) in [
        (Project::Java, ["java", "java", "java", "java"]),
        (Project::Kotlin, ["kt", "kt", "kt", "kt"]),
        // Odd files are Kotlin.
        (Project::Mixed, ["java", "kt", "java", "kt"]),
    ] {
        let sources = project_sources(project, 5, "rareMarker");
        let names: Vec<&str> = sources.iter().map(|(file, _)| file.as_str()).collect();
        assert_eq!(names.len(), 5, "{project:?}");
        for (file, (class, extension)) in names
            .iter()
            .zip(["Api", "Caller", "Other", "Noise3"].iter().zip(extensions))
        {
            assert_eq!(*file, format!("{class}.{extension}"), "{project:?}");
        }
        for (file, text) in &sources[..3] {
            assert_eq!(text.matches("rareMarker").count(), 1, "{project:?} {file}");
        }
        for (file, text) in &sources[3..] {
            assert!(text.contains("value()"), "{project:?} {file}");
            assert!(!text.contains("rareMarker"), "{project:?} {file}");
        }
    }
}

#[test]
fn a_location_is_the_first_occurrence_of_the_name() {
    assert_eq!(
        location("file:///a", "a\nbb value value", "value").unwrap(),
        json!({"uri": "file:///a", "range": {
            "start": {"line": 1, "character": 3},
            "end": {"line": 1, "character": 8}
        }})
    );
    assert!(location("file:///a", "nothing", "value").is_err());
}

#[test]
fn only_a_content_modified_error_is_asked_again() {
    for (result, interrupted) in [
        (Err(json!({"code": -32801})), true),
        (Err(json!({"code": -32802})), false),
        (Ok(json!({"code": -32801})), false),
    ] {
        assert_eq!(is_interrupted(&result), interrupted, "{result:?}");
    }
}

fn batch(token: &str, value: Value, at: Instant) -> Message {
    let mut message = json!({"method": "$/progress", "params": {"token": token}});
    message["params"]["value"] = value;
    Message {
        value: message,
        first: at,
        last: at,
    }
}

#[test]
fn an_answer_joins_the_response_with_the_batches_of_its_token() {
    let sent = Instant::now();
    let at = |ms| sent + Duration::from_millis(ms);
    let response = |result| Response {
        result,
        sent,
        first: at(30),
        last: at(40),
    };
    let notifications = [
        batch("other", json!(["x"]), at(1)),
        batch("t", json!([]), at(2)),
        batch("t", json!(["b"]), at(20)),
        batch("t", json!(["c"]), at(10)),
    ];
    let (locations, first) = answered(&response(Ok(json!(["a"]))), &notifications, "t").unwrap();
    assert_eq!(locations, ["a", "b", "c"]);
    assert_eq!(first, Some(at(10)));

    let (locations, first) = answered(&response(Ok(json!(["a"]))), &[], "t").unwrap();
    assert_eq!((locations.len(), first), (1, Some(at(30))));
    // An empty answer has no first result.
    let (locations, first) = answered(&response(Ok(json!([]))), &[], "t").unwrap();
    assert_eq!((locations.len(), first), (0, None));

    for (case, answer, events, message) in [
        ("an error", Err(json!({"code": 1})), vec![], "references: "),
        (
            "no array",
            Ok(json!(null)),
            vec![],
            "did not return an array",
        ),
        (
            "a late batch",
            Ok(json!([])),
            vec![batch("t", json!(["b"]), at(41))],
            "after the response",
        ),
        (
            "a bad batch",
            Ok(json!([])),
            vec![batch("t", json!("b"), at(1))],
            "invalid reference batch",
        ),
    ] {
        let error = answered(&response(answer), &events, "t").unwrap_err();
        assert!(error.to_string().contains(message), "{case}: {error}");
    }
}

#[test]
fn an_answer_is_exact_only_with_every_location_once() {
    let expected = [json!(1), json!(2)];
    for (actual, exact) in [
        (vec![json!(2), json!(1)], true),
        (vec![json!(1)], false),
        (vec![json!(1), json!(1)], false),
        (vec![json!(1), json!(2), json!(2)], false),
        (vec![json!(1), json!(3)], false),
    ] {
        assert_eq!(
            check_answer("value", &expected, &actual).is_ok(),
            exact,
            "{actual:?}"
        );
    }
}

#[test]
fn a_session_times_from_the_first_open_and_ranks_the_repeats() {
    let opened = Instant::now();
    let timing = |started_ms, first, complete, interruptions| Timing {
        started: opened + Duration::from_millis(started_ms),
        first,
        complete,
        interruptions,
    };
    let first = timing(500, 1.0, 2.0, 1);
    let edited = timing(0, 3.0, 4.0, 2);
    let repeated = [timing(0, 0.1, 0.3, 0), timing(0, 0.2, 0.4, 4)];
    let figures = session_figures(0.25, opened, [&first, &edited], &repeated, 5.0);
    let value = |name: &str| {
        figures
            .iter()
            .find(|f| f.name == name)
            .and_then(Figure::measured)
    };
    for (name, expected) in [
        ("index wait", 0.25),
        ("open to first result", 1.5),
        ("open to complete", 2.5),
        ("edit to complete", 5.0),
        (INTERRUPTED, 7.0),
        ("first first result", 1.0),
        ("first complete", 2.0),
        ("edited first result", 3.0),
        ("edited complete", 4.0),
        ("p95 repeated first result", 0.2),
        ("p50 repeated first result", 0.1),
        ("p95 repeated complete", 0.4),
        ("p50 repeated complete", 0.3),
    ] {
        assert_eq!(value(name), Some(expected), "{name}");
    }
}

#[test]
fn a_checks_only_summary_shows_interruptions_alone() {
    let record = Record {
        kind: "references".into(),
        label: "t".into(),
        gated: true,
        conditions: Conditions::current("release", None, true),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "java".into(),
            figures: with_budgets(
                vec![Figure::new(INTERRUPTED, Unit::Count, vec![1.0])],
                &budgets("rareMarker", false),
            ),
        }],
    };
    let summary = render_summary_mode(&record, &[], true);
    assert!(
        summary.ends_with(
            "| Project | Interrupted | Result |\n| --- | ---: | --- |\n| java | 1 (limit 0) | FAIL |\n"
        ),
        "{summary}"
    );
}
