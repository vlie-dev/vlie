// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_bench_harness::record::Unit;
use vlie_bench_harness::worktree_pair::{
    AttachCase, attach_points, changed_sources, sibling_entry,
};

#[test]
fn a_run_needs_a_run_a_file_and_a_change_within_the_files() {
    for (runs, files, changes, valid) in [
        (1, 1, 1, true),
        (0, 1, 1, false),
        (1, 0, 0, false),
        (1, 10, 0, false),
        (1, 10, 10, true),
        (1, 10, 11, false),
    ] {
        assert_eq!(
            attach_points(runs, files, changes, false).is_ok(),
            valid,
            "runs {runs}, files {files}, changes {changes}"
        );
    }
}

#[test]
fn scaling_adds_a_small_repository_and_larger_change_sets_within_the_files() {
    assert_eq!(attach_points(1, 10_000, 10, false).unwrap(), [(10_000, 10)]);
    assert_eq!(
        attach_points(1, 10_000, 10, true).unwrap(),
        [(2_000, 10), (10_000, 10), (10_000, 200), (10_000, 1_000)]
    );
    assert_eq!(
        attach_points(1, 100, 5, true).unwrap(),
        [(2_000, 10), (100, 5), (100, 100), (100, 100)]
    );
}

#[test]
fn the_changed_files_are_spread_over_the_repository() {
    for (files, changes, indices) in [
        (100, 4, vec![0, 25, 50, 75]),
        (10, 3, vec![0, 3, 6]),
        (3, 3, vec![0, 1, 2]),
        // More changes than files stay on the last one.
        (2, 3, vec![0, 1, 1]),
        (5, 0, vec![]),
    ] {
        assert_eq!(
            changed_sources(files, changes)
                .map(|(index, _)| index)
                .collect::<Vec<_>>(),
            indices,
            "{files} files, {changes} changes"
        );
    }
}

#[test]
fn the_sibling_session_states_what_it_shares_with_its_base() {
    let list = json!([
        {"root": "/w/base", "shared_entries": 1, "delta_files": 1},
        {"root": "/w/target", "shared_entries": 9000, "delta_files": 10}
    ]);
    assert_eq!(sibling_entry(&list, "/w/target").unwrap(), (9000, 10));
    for (answer, message) in [
        (json!([]), "missing from daemon list"),
        (json!({"root": "/w/target"}), "missing from daemon list"),
        (json!([{"root": "/w/target"}]), "shared entries"),
        (
            json!([{"root": "/w/target", "shared_entries": 1}]),
            "didn't attach",
        ),
        (
            json!([{"root": "/w/target", "shared_entries": -1, "delta_files": 1}]),
            "shared entries",
        ),
    ] {
        let error = sibling_entry(&answer, "/w/target").unwrap_err();
        assert!(error.to_string().contains(message), "{answer}: {error}");
    }
}

#[test]
fn the_report_sorts_the_times_and_counts_those_inside_the_budget() {
    let report = AttachCase {
        files: 100,
        changes: 10,
        shared: 90,
        delta: 10,
        samples: vec![0.300, 0.100, 0.200],
        rss_before: Some(3 * 1024 * 1024),
        rss_deltas: vec![5.0 * 1048576.0, 1048576.0, 2.0 * 1048576.0],
    }
    .render();
    // 200 ms is not under the 200 ms budget.
    assert_eq!(
        report,
        "attach sibling (100 files, 10 modified, 90 shared, delta 10): median 200.0 ms, \
         min 100.0 ms, max 300.0 ms (1/3 within 200 ms budget)\n\
         daemon RSS: warm base 3.0 MiB, sibling attach delta median 2.0 MiB\n"
    );
}

#[test]
fn memory_that_was_never_read_is_not_reported() {
    let report = AttachCase {
        files: 1,
        changes: 1,
        shared: 0,
        delta: 0,
        samples: vec![0.010],
        rss_before: None,
        rss_deltas: vec![],
    }
    .render();
    assert!(!report.contains("RSS"), "{report}");
    let record = AttachCase {
        files: 100,
        changes: 10,
        shared: 90,
        delta: 10,
        samples: vec![0.1],
        rss_before: None,
        rss_deltas: vec![],
    }
    .into_record();
    assert_eq!(
        record.name,
        "generated 100-file worktree pair with 10 changes"
    );
    assert_eq!(record.figures.len(), 1);
    assert_eq!(record.figures[0].name, "attach");

    let record = AttachCase {
        files: 100,
        changes: 10,
        shared: 90,
        delta: 10,
        samples: vec![0.1],
        rss_before: Some(0),
        rss_deltas: vec![4.0],
    }
    .into_record();
    let growth = record.figure("rss_delta").unwrap();
    assert_eq!(
        (growth.unit, growth.samples.as_slice()),
        (Unit::Bytes, [4.0].as_slice())
    );
}
