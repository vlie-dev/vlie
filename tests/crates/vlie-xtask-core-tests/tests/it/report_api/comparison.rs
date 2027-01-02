// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{
    Artifacts, Pipeline, Status, Value, Written, json, latency, listed, needs, record,
    report_with_previous,
};

/// Compare against exactly the snapshot written by the preceding public run.
fn drift(old: &Value, new: &Value) -> (Written, Vec<(Status, String)>) {
    let jobs = needs(&json!({"binaries": "skipped"}));
    let base = Artifacts::new().with("lsp-a", "a.json", old);
    let snapshot = base.write(Pipeline::Ci, &jobs).1.snapshot;
    let previous = snapshot.to_string();
    let artifacts = Artifacts::new().with("lsp-a", "a.json", new);
    let written = report_with_previous(Pipeline::Ci, &artifacts, &jobs, Some(&previous)).1;
    let findings = listed(&written.report);
    (written, findings)
}

/// `REQ-3918`: a rise is a regression when it exceeds the larger spread and
/// 5 %.
#[test]
fn a_regression_exceeds_the_noise_of_both_runs() {
    let regression = |old: &[f64], new: &[f64]| {
        let (old, new) = (latency(old), latency(new));
        let (written, _) = drift(
            &record("lsp-gate", true, &old),
            &record("lsp-gate", true, &new),
        );
        written.report["performance"]["figures"][0]["change"]["regression"]
            .as_bool()
            .unwrap()
    };
    assert!(!regression(&[0.0100], &[0.0104]));
    assert!(regression(&[0.0100], &[0.0106]));
    assert!(!regression(&[0.0100, 0.0120], &[0.0118]));
    assert!(!regression(&[0.0100], &[0.0118, 0.0142]));
    assert!(regression(&[0.0100, 0.0120], &[0.0122]));
    assert!(!regression(&[0.0100], &[0.0050]));
}

/// `REQ-3919`: more than 10 % past the noise is reported, and never fails the
/// run by itself.
#[test]
fn a_drift_of_more_than_a_tenth_is_a_warning() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let new = |value| record("lsp-gate", true, &latency(&[value]));
    let (written, findings) = drift(&old, &new(0.0108));
    assert!(findings.is_empty());
    assert!(written.summary.contains("+8.0 % from 10.00 ms, regression"));

    let (written, findings) = drift(&old, &new(0.012));
    let message = "p, p95 hover: rose by 20.0 %, from 10.00 ms to 12.00 ms, with a noise of 5.0 %";
    assert_eq!(findings, [(Status::Warn, message.to_owned())]);
    assert_eq!(written.report["status"], "warn");
}

/// `REQ-3919`: the whole check and its peak memory have no budget, and their
/// changes are watched.
#[test]
fn a_whole_check_is_watched_without_a_budget() {
    let check = |total: f64, rss: f64| {
        let figures = json!([
            {"name": "total", "unit": "seconds", "samples": [total]},
            {"name": "peak_rss", "unit": "bytes", "samples": [rss]},
            {"name": "file_analysis", "unit": "seconds", "samples": [total]}
        ]);
        record("check", false, &figures)
    };
    let (written, findings) = drift(&check(1.0, 1e8), &check(1.2, 1.2e8));
    assert_eq!(
        written.report["performance"]["figures"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(findings.len(), 2);
    assert!(
        findings
            .iter()
            .all(|(severity, _)| *severity == Status::Warn)
    );
}

#[test]
fn another_processor_of_a_runner_class_compares_with_a_note() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut new = record("lsp-gate", true, &latency(&[0.012]));
    new["conditions"]["cpu_model"] = "Xeon".into();
    let (written, findings) = drift(&old, &new);
    let change = "the CPU model changed from EPYC to Xeon";
    assert_eq!(
        written.report["performance"]["notes"],
        json!([format!("p (a-lsp-gate): {change}")])
    );
    assert!(findings[0].1.ends_with(change), "{findings:?}");
}

#[test]
fn other_conditions_do_not_compare() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    for (condition, name) in [
        ("runner_class", "runner class"),
        ("machine", "machine"),
        ("profile", "build profile"),
        ("jobs", "worker count"),
        ("cache", "stub cache"),
    ] {
        let mut new = record("lsp-gate", true, &latency(&[0.030]));
        new["conditions"][condition] = "x".into();
        let (written, findings) = drift(&old, &new);
        assert!(findings.is_empty(), "{condition}: {findings:?}");
        assert!(written.report["performance"]["figures"][0]["change"].is_null());
        let note = written.report["performance"]["notes"][0].as_str().unwrap();
        assert!(
            note.contains(&format!("isn't compared: the {name} was ")),
            "{note}"
        );
    }
}

#[test]
fn a_figure_that_vanished_is_a_warning() {
    let old = record("lsp-gate", true, &latency(&[0.010]));
    let mut renamed = latency(&[0.010]);
    renamed[0]["name"] = "p95 completion".into();
    let (_, findings) = drift(&old, &record("lsp-gate", true, &renamed));
    let message = "the previous snapshot has figures that this run lacks: p, p95 hover";
    assert_eq!(findings, [(Status::Warn, message.to_owned())]);
}

/// A run that failed in part publishes what it measured, and the next one
/// compares with that. Only the figures that this run lacks count against it.
#[test]
fn a_previous_snapshot_may_lack_figures_and_records() {
    let hover = record("lsp-gate", true, &latency(&[0.010]));
    let mut both = hover.clone();
    let completion = json!({
        "name": "p95 completion", "unit": "seconds", "samples": [0.010],
        "budget": {"limit": 0.05, "inclusive": false}
    });
    both["projects"][0]["figures"]
        .as_array_mut()
        .unwrap()
        .push(completion);
    let (written, findings) = drift(&hover, &both);
    assert_eq!(findings, []);
    let changes = written.report["performance"]["figures"]
        .as_array()
        .unwrap()
        .iter();
    let changes: Vec<_> = changes.map(|figure| !figure["change"].is_null()).collect();
    assert_eq!(changes, [true, false]);

    // The measurement of the previous run failed, so its record is absent.
    let failed = record("lsp-gate", true, &latency(&[]));
    let (written, findings) = drift(&failed, &hover);
    assert_eq!(findings, []);
    assert!(!written.report["performance"]["previous"].is_null());
    let note = "p (a-lsp-gate) isn't compared: the previous snapshot lacks it";
    assert_eq!(written.report["performance"]["notes"], json!([note]));

    let (_, findings) = drift(&hover, &failed);
    let missing = "p, p95 hover: the budgeted figure is missing";
    assert_eq!(findings, [(Status::Fail, missing.to_owned())]);
    let other = record("check", false, &json!([]));
    assert_eq!(drift(&hover, &other).1, []);
}

#[test]
fn a_previous_snapshot_may_be_absent_and_not_malformed() {
    let findings = |previous: Option<&str>| {
        let artifacts = Artifacts::new();
        let jobs = json!({"binaries": "skipped"});
        listed(
            &report_with_previous(Pipeline::Ci, &artifacts, &needs(&jobs), previous)
                .1
                .report,
        )
    };
    assert!(findings(None).is_empty());
    for (text, severity) in [
        ("{", Status::Fail),
        (r#"{"schema_version": 1}"#, Status::Fail),
        (r#"{"schema_version": 2}"#, Status::Warn),
    ] {
        assert_eq!(findings(Some(text))[0].0, severity, "{text}");
    }
}
