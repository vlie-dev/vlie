// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::{
    outcome::Tally,
    record::{Conditions, Unit},
};
use vlie_bench_servers::servers::record::{
    ComparisonConditions, ComparisonRecord, Kind, ProjectResult, ScenarioResult, ServerConditions,
    ServerResult, project_lines, summary,
};

fn scenario(kind: Kind, runs: Vec<Vec<f64>>) -> ScenarioResult {
    let mut outcomes = Tally::default();
    for _ in runs.iter().flatten() {
        outcomes.add(Outcome::Passed);
    }
    outcomes.add(Outcome::Timeout);
    ScenarioResult {
        id: "E1".to_string(),
        figure: "completion after a dot".to_string(),
        start: "request first byte".to_string(),
        stop: "response first byte".to_string(),
        unit: Unit::Seconds,
        kind,
        runs,
        first_round: vec![0.2],
        outcomes,
    }
}

#[test]
fn a_per_request_figure_reports_its_pooled_tail_with_the_sample_count() {
    let line = summary(&scenario(
        Kind::PerRequest,
        vec![vec![0.010, 0.020], vec![0.030]],
    ));
    assert_eq!(
        line,
        "p50 20.0 ms p95 max 30.0 ms p99 max 30.0 ms max 30.0 ms (n=3), first round 200.0 ms"
    );
}

/// REQ-3949: twenty samples estimate a p95, and a p99 needs a hundred.
#[test]
fn a_percentile_with_enough_samples_is_printed_as_an_estimate() {
    let samples = |n: u32| (1..=n).map(f64::from).collect::<Vec<_>>();
    for (n, line) in [
        (
            20,
            "p50 10.00 s p95 19.00 s p99 max 20.00 s max 20.00 s (n=20)",
        ),
        (
            100,
            "p50 50.00 s p95 95.00 s p99 99.00 s max 100.00 s (n=100)",
        ),
    ] {
        let mut result = scenario(Kind::PerRequest, vec![samples(n)]);
        result.first_round.clear();
        assert_eq!(summary(&result), line, "{n}");
    }
}

#[test]
fn a_per_run_figure_reports_its_minimum_and_spread() {
    let line = summary(&scenario(Kind::PerRun, vec![vec![2.0], vec![2.2]]));
    assert_eq!(line, "2.00 s (spread 10%), first round 200.0 ms");
}

#[test]
fn a_figure_without_a_passed_sample_says_so() {
    for (kind, text) in [
        (Kind::PerRequest, "no passed samples"),
        (Kind::PerRun, "no passed runs"),
    ] {
        let mut result = scenario(kind, vec![vec![], vec![]]);
        assert_eq!(summary(&result), format!("{text}, first round 200.0 ms"));
        result.first_round.clear();
        assert_eq!(summary(&result), text);
    }
}

/// REQ-3978: the first round is the fastest of its own samples, and no
/// part of the warm figure.
#[test]
fn the_first_round_is_reported_apart() {
    let mut result = scenario(Kind::PerRun, vec![vec![1.0]]);
    result.first_round = vec![4.0, 3.0];
    assert_eq!(summary(&result), "1.00 s (spread 0%), first round 3.00 s");
}

#[test]
fn a_value_is_printed_in_its_unit() {
    for (unit, value, text) in [
        (Unit::Seconds, 0.0, "0.0 ms"),
        (Unit::Seconds, 0.0004, "0.4 ms"),
        (Unit::Seconds, 0.999, "999.0 ms"),
        (Unit::Seconds, 1.0, "1.00 s"),
        (Unit::Seconds, 61.5, "61.50 s"),
        (Unit::Bytes, 0.0, "0 MB"),
        (Unit::Bytes, 1_500_000_000.0, "1500 MB"),
        (Unit::Bytes, 2_400_000.0, "2 MB"),
        (Unit::Count, 12.0, "12"),
        (Unit::Percent, 12.34, "12.3%"),
    ] {
        let mut result = scenario(Kind::PerRun, vec![vec![value]]);
        result.unit = unit;
        result.first_round.clear();
        assert_eq!(
            summary(&result),
            format!("{text} (spread 0%)"),
            "{unit:?} {value}"
        );
    }
}

#[test]
fn a_saved_record_reads_back_unchanged() {
    let record = sample_record();
    let root = tempfile::tempdir().unwrap();
    let path = record.save(root.path()).unwrap();
    assert_eq!(
        path,
        root.path()
            .join("target/bench/0123abc-dirty-servers-t.json")
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        serde_json::from_str::<ComparisonRecord>(&text).unwrap(),
        record
    );
    let value: Value = serde_json::from_str(&text).unwrap();
    let saved = &value["projects"][0]["servers"][0]["scenarios"][0];
    assert_eq!(saved["kind"], json!("per-request"));
}

#[test]
fn a_record_that_cannot_be_written_names_the_path() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("target"), "").unwrap();
    let error = sample_record().save(root.path()).unwrap_err().to_string();
    assert!(error.starts_with("creating "), "{error}");
    let root = tempfile::tempdir().unwrap();
    let taken = root
        .path()
        .join("target/bench/0123abc-dirty-servers-t.json");
    std::fs::create_dir_all(&taken).unwrap();
    let error = sample_record().save(root.path()).unwrap_err().to_string();
    assert!(error.starts_with("writing "), "{error}");
}

/// REQ-3942: the report names the conditions and each server with its
/// version, import and persisted state.
#[test]
fn the_report_states_the_conditions_of_every_server() {
    let report = sample_record().report();
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(
        lines[1..5],
        [
            "JDK Temurin 25, heap 8g, -XX:+UseG1GC, page cache warmed, network offline, 2 runs",
            "positions: first, last, even",
            "server jls = java-language-server 1 (imports: self; keeps nothing between sessions)",
            "not measured: jdtls: no installation",
        ]
    );
    assert!(lines[0].contains("0123abc-dirty"), "{report}");
    assert_eq!(&lines[5..7], ["", "guava"]);
    assert_eq!(
        lines[7],
        "  E1 completion after a dot (request first byte -> response first byte)"
    );
    assert!(lines[8].starts_with("      jls"), "{report}");
    assert!(
        lines[8].ends_with("; passed 1/2, timeout 1 [build not imported]"),
        "{report}"
    );
}

fn row(id: &str, figure: &str) -> ScenarioResult {
    ScenarioResult {
        id: id.to_string(),
        figure: figure.to_string(),
        ..scenario(Kind::PerRun, vec![vec![1.0]])
    }
}

fn server(name: &str, imported: bool, scenarios: Vec<ScenarioResult>) -> ServerResult {
    ServerResult {
        server: name.to_string(),
        imported,
        scenarios,
    }
}

fn titles(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .filter(|l| !l.starts_with(' '))
        .filter_map(|l| l.split(" (").next())
        .collect()
}

/// `E10` sorts before `E2` as text, and the catalog lists it after; an
/// identifier the catalog lacks follows every listed one.
#[test]
fn the_report_lists_scenarios_in_catalog_order() {
    let project = ProjectResult {
        project: "guava".to_string(),
        servers: vec![server(
            "vlie",
            true,
            vec![
                row("Z1", "d"),
                row("E10", "b"),
                row("E2", "z"),
                row("E2", "a"),
                row("A1", "c"),
            ],
        )],
    };
    let lines = project_lines(&project);
    assert_eq!(titles(&lines), ["A1 c", "E2 a", "E2 z", "E10 b", "Z1 d"]);
}

/// REQ-3947: one line per server under its scenario, and only a server that
/// didn't import the build is flagged.
#[test]
fn servers_share_a_scenarios_heading_and_only_the_unimported_is_flagged() {
    let project = ProjectResult {
        project: "guava".to_string(),
        servers: vec![
            server("vlie", true, vec![row("E1", "x")]),
            server("jdtls", false, vec![row("E1", "x"), row("E2", "y")]),
        ],
    };
    let lines = project_lines(&project);
    assert_eq!(titles(&lines), ["E1 x", "E2 y"]);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(lines[1].starts_with("    vlie "), "{lines:?}");
    assert!(!lines[1].contains("not imported"), "{lines:?}");
    assert!(lines[2].starts_with("    jdtls "), "{lines:?}");
    assert!(lines[2].ends_with("[build not imported]"), "{lines:?}");
    let none = ProjectResult {
        project: "guava".to_string(),
        servers: Vec::new(),
    };
    assert!(project_lines(&none).is_empty());
}

fn sample_record() -> ComparisonRecord {
    ComparisonRecord {
        label: "t".to_string(),
        conditions: Conditions {
            revision: "0123abc-dirty".to_string(),
            profile: "dist".to_string(),
            machine: "linux x86_64, 8 cores".to_string(),
            runner_class: None,
            cpu_model: None,
            jobs: "auto".to_string(),
            cache: "cold".to_string(),
            load: None,
        },
        comparison: ComparisonConditions {
            jdk: "Temurin 25".to_string(),
            heap: "8g".to_string(),
            collector: "-XX:+UseG1GC".to_string(),
            page_cache: "warmed".to_string(),
            network: "offline".to_string(),
            position_rule: "first, last, even".to_string(),
            runs: 2,
        },
        servers: vec![ServerConditions {
            id: "jls".to_string(),
            name: "java-language-server".to_string(),
            version: "1".to_string(),
            settings: Value::Null,
            import: "self".to_string(),
            persisted_state: "keeps nothing between sessions".to_string(),
        }],
        skipped: vec!["jdtls: no installation".to_string()],
        projects: vec![ProjectResult {
            project: "guava".to_string(),
            servers: vec![server(
                "jls",
                false,
                vec![scenario(Kind::PerRequest, vec![vec![0.01]])],
            )],
        }],
    }
}
