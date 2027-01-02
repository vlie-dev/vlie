// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;

use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlied::bench::{
    LibrarySymbolRun, QueryRetained, WorkspaceRun, measure_edit, measure_library_symbols,
    min_spread, render_report, reset_caches, run_child, run_workspace,
};

// A real cancellation in either diagnostic pass must abort the measurement.
#[test]
fn edit_measurement_propagates_either_analysis_failure() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_salsa::CallCancellation;

    for (name, source) in [
        ("A.java", "class A { void f() { int x = 1; } }"),
        ("A.kt", "fun f() { val x = 1 }"),
    ] {
        for (query, execution, edited) in
            [("syntax_diagnostics(", 1, false), ("full_cst(", 2, true)]
        {
            let cancellation = Arc::new(CallCancellation::default());
            let executions = Arc::new(AtomicUsize::new(0));
            let mut db = VlieDatabase::with_event_hook({
                let cancellation = cancellation.clone();
                let executions = executions.clone();
                move |event: salsa::Event| {
                    if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                        && format!("{:?}", event.kind).contains(query)
                        && executions.fetch_add(1, Ordering::AcqRel) + 1 == execution
                    {
                        cancellation.cancel();
                    }
                }
            });
            let mut vfs = Vfs::new();
            let project = tempfile::tempdir().unwrap();
            std::fs::write(project.path().join(name), source).unwrap();
            let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project.path());
            let files: Vec<_> = report
                .files_indexed
                .iter()
                .filter_map(|&id| db.lookup_file(id))
                .collect();
            assert_eq!(
                executions.load(Ordering::Acquire),
                0,
                "{name}: {query} before measurement"
            );
            db.set_call(Some(cancellation.clone()));
            let result = measure_edit(&mut db, &files);
            assert_eq!(
                result,
                Err(vlie_analysis::DriverError::Cancelled),
                "{name}: {query} execution {execution}"
            );
            assert_eq!(
                executions.load(Ordering::Acquire),
                execution,
                "{name}: {query}"
            );
            assert!(cancellation.finish(), "{name}: {query} did not cancel");
            db.set_call(None);
            assert_eq!(
                files[0].content(&db).len(),
                source.len() + usize::from(edited),
                "{name}: {query} edit state"
            );
        }
    }
}

#[test]
fn edit_measurement_without_a_body_has_no_duration() {
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("A.java"), "interface A { void f(); }").unwrap();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, project.path());
    let files: Vec<_> = report
        .files_indexed
        .iter()
        .filter_map(|&id| db.lookup_file(id))
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(measure_edit(&mut db, &files), Ok(None));
}

fn startup_run(files: usize, milliseconds: u64) -> WorkspaceRun {
    WorkspaceRun {
        files,
        fully_parsed: Duration::from_millis(milliseconds),
        peak_rss_after_indexing: None,
        rss_after_indexing: None,
        peak_rss_after_persisting: None,
        rss_after_persisting: None,
        private_after_persisting: None,
        edit_reanalysis: None,
        library_symbols: None,
    }
}

#[test]
fn startup_report_compares_the_first_and_fastest_later_runs_with_strict_targets() {
    let run = |milliseconds| startup_run(50_000, milliseconds);
    let report = render_report(&[run(9_500), run(2_500), run(2_000)], None);
    assert!(report.contains("Workspace of 50000 file(s)"));
    assert!(report.contains("cold  9.500s (target under 10 s: met)"));
    assert!(report.contains("warm  2.000s (0.500s spread; target under 2 s: missed)"));

    let report = render_report(&[run(10_000), run(1_500)], None);
    assert!(report.contains("cold  10.000s (target under 10 s: missed)"));
    assert!(report.contains("warm  1.500s (0.000s spread; target under 2 s: met)"));
}

#[test]
fn startup_report_names_reference_size_and_missing_warm_sample() {
    for files in [49_999, 50_001] {
        let report = render_report(&[startup_run(files, 500)], None);
        assert!(report.contains(&format!("Workspace of {files} file(s)")));
        assert!(report.contains("Startup targets are stated for 50,000 files"));
        assert!(report.contains("warm  n/a (target under 2 s: no measurement)"));
    }
}

#[test]
fn resetting_startup_caches_clears_previous_runs_and_preserves_other_project_data() {
    let project = tempfile::tempdir().unwrap();
    let library_cache = project.path().join(".vlie/cache/workspace-bench");
    let store_base = vlie_item_tree::persist::workspace_store_dir_in(
        project.path(),
        &library_cache.join("vlie"),
    );
    let store = store_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    let other_format = store_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION + 1));
    let other_cache = vlie_library_index::default_cache_dir(Some(project.path()));
    for directory in [&store, &other_format, &library_cache, &other_cache] {
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(directory.join("prior-run"), "").unwrap();
    }

    reset_caches(project.path()).unwrap();
    assert!(!store.exists());
    assert!(!library_cache.exists());
    assert!(!other_format.exists());
    assert!(other_cache.join("prior-run").is_file());
    reset_caches(project.path()).unwrap();
}

#[test]
fn min_spread_reports_the_minimum_and_the_range_above_it() {
    assert_eq!(min_spread([3.0, 1.0, 2.0].into_iter()), Some((1.0, 2.0)));
    assert_eq!(min_spread(std::iter::empty()), None);
}

#[test]
fn the_report_gives_the_library_symbol_warm_start() {
    let run = |first: u64, built: usize| WorkspaceRun {
        files: 3,
        fully_parsed: Duration::from_millis(500),
        peak_rss_after_indexing: None,
        rss_after_indexing: None,
        peak_rss_after_persisting: None,
        rss_after_persisting: None,
        private_after_persisting: None,
        edit_reanalysis: None,
        library_symbols: Some(LibrarySymbolRun {
            archives: 7,
            first_search: Duration::from_millis(first),
            repeat_search: Duration::from_millis(4),
            class_indexes_built: built,
            symbol_indexes_built: built,
        }),
    };
    let report = render_report(&[run(9_000, 7), run(300, 0)], None);
    assert!(report.contains("Library symbols over 7 archive(s)"));
    assert!(report.contains("first search, cold         9.000s (7 class and 7 symbol"));
    assert!(report.contains("first search, hot          0.300s"));
    assert!(report.contains("warm start with libraries  0.800s"));
    assert!(report.contains("indexes built, hot         0"));
}

#[test]
fn the_report_says_when_retained_bytes_are_unavailable() {
    let run = WorkspaceRun {
        files: 3,
        fully_parsed: Duration::from_millis(10),
        peak_rss_after_indexing: Some(1_048_576),
        rss_after_indexing: None,
        peak_rss_after_persisting: Some(2_097_152),
        rss_after_persisting: None,
        private_after_persisting: None,
        edit_reanalysis: None,
        library_symbols: None,
    };
    let report = render_report(&[run], None);
    assert!(report.contains("time to FullyParsed, cold  0.010s"));
    assert!(report.contains("time to FullyParsed, warm  n/a"));
    assert!(report.contains("RSS, every file closed     n/a"));
    assert!(report.contains("peak RSS after persisting  2.0 MiB"));
    assert!(report.contains("--features alloc-stats"));
}

#[test]
fn run_workspace_rejects_missing_project_dir_without_creating_cache() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-project");
    let err = run_workspace(&missing, 1, 10, false, vlie::cli::LogFormat::Human).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    assert!(!missing.exists());
    assert!(!missing.join(".vlie/cache").exists());
}

#[test]
fn run_workspace_rejects_zero_runs_before_setting_up_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    // A missing workspace ensures this test never starts a measurement,
    // including before the validation is added.
    let missing = dir.path().join("missing-project");
    let error = run_workspace(&missing, 0, 10, false, vlie::cli::LogFormat::Human).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("--runs"), "{error}");
    assert!(!missing.exists());
}

#[test]
fn retained_report_round_trips_samples_with_zero_source_bytes() {
    let sample = QueryRetained::from_sample("item_tree", 2, 0, 1024);
    let encoded = serde_json::to_string(&sample).unwrap();
    let decoded: QueryRetained = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.mean_bytes, 512.0);
    assert!(render_report(&[], Some(&[decoded])).contains("n/a B per KiB of source"));

    let empty = QueryRetained::from_sample("item_tree", 0, 0, 0);
    assert!(render_report(&[], Some(&[empty])).contains("n/a B per KiB of source"));

    let nonempty = QueryRetained::from_sample("item_tree", 2, 2048, 1024);
    let value = serde_json::to_value(nonempty).unwrap();
    assert_eq!(value["bytes_per_source_kib"], 512.0);
}

#[test]
fn run_child_rejects_unknown_mode() {
    let dir = tempfile::tempdir().unwrap();
    let err = run_child(dir.path(), "bogus", 10).unwrap_err();
    assert!(
        err.to_string().contains("unknown bench mode 'bogus'"),
        "{err}"
    );
}

#[test]
fn render_report_handles_empty_runs_and_retained_queries() {
    let retained = [QueryRetained {
        query: "item_tree".into(),
        files: 4,
        mean_bytes: 128.0,
        bytes_per_source_kib: Some(64.0),
    }];
    let report = render_report(&[], Some(&retained));
    assert!(
        report.contains("Workspace of 0 file(s), 0 run(s)"),
        "{report}"
    );
    assert!(
        report.contains("time to FullyParsed, cold  n/a"),
        "{report}"
    );
    assert!(
        report.contains("Retained per file by never-evicted queries:"),
        "{report}"
    );
    assert!(report.contains("item_tree"), "{report}");
    assert!(report.contains("over 4 file(s)"), "{report}");
}

#[test]
fn measure_library_symbols_returns_none_for_empty_classpath() {
    let mut db = VlieDatabase::new();
    assert!(measure_library_symbols(&db).is_none());

    let empty = vlie_salsa::ClasspathInput::new(&db, Arc::from([]));
    db.set_classpath(empty);
    assert!(measure_library_symbols(&db).is_none());
}
