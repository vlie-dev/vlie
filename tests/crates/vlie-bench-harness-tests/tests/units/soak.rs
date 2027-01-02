// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use std::time::{Duration, Instant};
use vlie_bench_harness::lsp_client::{Response, WaitError};
use vlie_bench_harness::record::Unit;
use vlie_bench_harness::sampler::{Sample, milestone_figures, window_rss};
use vlie_bench_harness::soak::collect_completions;

fn readings(at: &[(u64, u64)], start: Instant) -> Vec<Sample> {
    at.iter()
        .map(|&(ms, resident)| Sample {
            at: start + Duration::from_millis(ms),
            resident,
            cpu_ms: 0,
        })
        .collect()
}

/// A window's memory is the last reading before its end, and only a sampler
/// that has read since the window before gives one.
#[test]
fn a_window_needs_a_reading_newer_than_the_one_before() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let samples = readings(&[(100, 10), (200, 20), (300, 30)], start);
    for (since, end, expected) in [
        (0, 250, Ok(20)),
        (200, 300, Ok(30)),
        (300, 400, Err("no new RSS sample in window 3")),
        (150, 175, Err("no new RSS sample in window 3")),
        (0, 50, Err("missing RSS window 3")),
    ] {
        let rss = window_rss(&samples, at(since), at(end), 3).map_err(|e| e.to_string());
        assert_eq!(rss, expected.map_err(str::to_string), "{since}..{end}");
    }
}

/// A milestone's memory is the first reading at or after it, and what no
/// reading covers is reported.
#[test]
fn milestones_take_the_first_reading_after_them() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let samples = readings(&[(100, 30), (200, 20)], start);
    let (figures, missing) = milestone_figures(
        &samples,
        &[
            ("initialize", at(0)),
            ("indexed", at(200)),
            ("settled", at(201)),
        ],
    );
    let figures: Vec<(&str, Unit, &[f64])> = figures
        .iter()
        .map(|f| (f.name.as_str(), f.unit, f.samples.as_slice()))
        .collect();
    assert_eq!(
        figures,
        [
            ("RSS at initialize", Unit::Bytes, &[30.0][..]),
            ("RSS at indexed", Unit::Bytes, &[20.0]),
            ("peak RSS", Unit::Bytes, &[30.0]),
        ]
    );
    assert_eq!(missing, ["missing RSS at settled"]);

    let (figures, missing) = milestone_figures(&[], &[("diagnostics", at(0))]);
    assert!(figures.is_empty());
    assert_eq!(missing, ["missing RSS at diagnostics", "missing peak RSS"]);
}

fn answer(result: Result<Value, Value>, took: Duration) -> Response {
    let sent = Instant::now();
    Response {
        result,
        sent,
        first: sent + took,
        last: sent + took * 2,
    }
}

/// A valid completion adds its latency to its window, or a zero in a
/// correctness run.
#[test]
fn a_valid_completion_is_kept_in_its_window() {
    for (checks_only, kept) in [(false, 0.25), (true, 0.0)] {
        let mut samples = vec![Vec::new(), Vec::new()];
        let response = answer(Ok(json!([{"label": "length"}])), Duration::from_millis(250));
        collect_completions(&mut samples, vec![(1, Ok(response))], "length", checks_only).unwrap();
        assert_eq!(samples, [vec![], vec![kept]], "{checks_only}");
    }
}

/// The first failure is reported, and the answers after it are still kept.
#[test]
fn failed_soak_completion_reports_the_cause() {
    for (result, expected) in [
        (
            Err(json!({"code": -32801, "message": "project changed"})),
            "project changed",
        ),
        (Ok(json!([])), "expected label missing"),
    ] {
        let mut samples = vec![Vec::new(), Vec::new()];
        let good = answer(Ok(json!([{"label": "length"}])), Duration::ZERO);
        let later = answer(Ok(json!([{"label": "other"}])), Duration::ZERO);
        let error = collect_completions(
            &mut samples,
            vec![
                (0, Ok(answer(result, Duration::ZERO))),
                (1, Ok(good)),
                (1, Ok(later)),
            ],
            "length",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("window 1 for length"), "{error}");
        assert_eq!(samples, [vec![], vec![0.0]]);
    }
    let invalid = vec![(
        usize::MAX,
        Ok(answer(Ok(json!([{"label": "length"}])), Duration::ZERO)),
    )];
    let error = collect_completions(&mut [Vec::new()], invalid, "length", false).unwrap_err();
    assert!(error.to_string().contains("invalid window"));
    let lost = vec![(0, Err(WaitError::Exited.into()))];
    let error = collect_completions(&mut [Vec::new()], lost, "length", false).unwrap_err();
    assert_eq!(error.downcast_ref::<WaitError>(), Some(&WaitError::Exited));
}
