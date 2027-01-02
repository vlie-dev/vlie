// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufReader, Write as _};
use std::net::Shutdown;

use vlie_lsp::debug::QueryMemory;

use anyhow::Result;
use serde_json::json;
use std::thread;
use std::time::Duration;
use vlie_bench::bench::memory::{
    ANALYSIS_JOBS, BATCH_LIMIT, BATCH_PEAK, CHECKPOINTS, FILES, LSP_LIMIT, RANKED_QUERIES,
    batch_peak, budget, checkpoint_figures, diagnostics_answered, edited_value, record,
    reference_pair, render_checkpoint, rss_figure, sample, settled_memory,
};
use vlie_bench_harness::record::{Conditions, Record};
use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};
use vlie_lsp::debug::{Memory, Metrics};

#[test]
fn both_memory_budgets_reject_the_limit_and_missing_readings() {
    let output = &mut String::new();
    for limit in [LSP_LIMIT, BATCH_LIMIT] {
        assert!(budget(output, "reference", limit - 1, limit).unwrap());
        assert!(!budget(output, "reference", limit, limit).unwrap());
        assert!(!budget(output, "reference", limit + 1, limit).unwrap());
        assert!(!budget(output, "reference", 0, limit).unwrap());
    }
}

/// Every reading is in the saved record with its limit, one that never
/// came included, and a breach is a figure over its limit.
#[test]
fn the_record_keeps_every_reading_beside_its_limit() {
    let memory = |rss_bytes| Memory {
        rss_bytes,
        peak_rss_bytes: Some(LSP_LIMIT + 1),
        queries: vec![QueryMemory {
            query: "item_tree".to_owned(),
            memos: 2,
            bytes: 70,
        }],
    };
    let mut figures = checkpoint_figures(CHECKPOINTS[0], &memory(LSP_LIMIT - 1));
    figures.extend(checkpoint_figures(CHECKPOINTS[1], &memory(LSP_LIMIT)));
    figures.push(rss_figure(BATCH_PEAK.to_owned(), Some(0), BATCH_LIMIT));
    let conditions = Conditions::current("release", Some(ANALYSIS_JOBS), true);
    let measured = record("test", conditions, figures);

    let root = tempfile::tempdir().unwrap();
    let path = measured.save(root.path()).unwrap();
    let loaded = Record::load(root.path(), path.to_str().unwrap()).unwrap();
    assert_eq!(loaded, measured);
    assert_eq!((loaded.kind.as_str(), loaded.gated), ("memory", true));
    assert_eq!(loaded.conditions.jobs, "2");
    assert_eq!(loaded.conditions.cache, "cold");

    let rows: Vec<_> = loaded.projects[0]
        .figures
        .iter()
        .map(|figure| {
            let limit = figure.budget.map(|budget| {
                assert!(!budget.inclusive, "{}", figure.name);
                budget.limit
            });
            (figure.name.as_str(), figure.measured(), limit)
        })
        .collect();
    let (server, batch) = (LSP_LIMIT as f64, BATCH_LIMIT as f64);
    assert_eq!(
        rows,
        [
            (
                "server RSS after indexing",
                Some(server - 1.0),
                Some(server)
            ),
            ("server peak RSS after indexing", Some(server + 1.0), None),
            ("query memos after indexing", Some(70.0), None),
            ("server RSS after 100 edits", Some(server), Some(server)),
            ("server peak RSS after 100 edits", Some(server + 1.0), None),
            ("query memos after 100 edits", Some(70.0), None),
            ("batch peak RSS", None, Some(batch)),
            ("server RSS after closing documents", None, Some(server)),
        ]
    );
    let missed: Vec<_> = loaded.projects[0]
        .figures
        .iter()
        .filter(|figure| !figure.meets_budget())
        .map(|figure| figure.name.as_str())
        .collect();
    assert_eq!(
        missed,
        [
            "server RSS after 100 edits",
            "batch peak RSS",
            "server RSS after closing documents"
        ]
    );
}

fn sample_with(
    availability: &str,
    files: usize,
    open_documents: usize,
    memory: Option<Memory>,
    timeout: Duration,
) -> Result<Memory> {
    let (mut client, server) = connected();
    let close = server.try_clone().unwrap();
    let metrics = Metrics {
        availability: availability.to_owned(),
        files,
        open_documents,
        semantic_token_documents: 0,
        library_documents: 0,
        working_set: Vec::new(),
        work_counts: Default::default(),
        phase_times_ms: None,
        memory,
    };
    let worker = thread::spawn(move || {
        let mut input = BufReader::new(server);
        while let Some(request) = read_frame(&mut input) {
            assert_eq!(request["method"], "vlie/metrics");
            assert_eq!(request["params"], json!({"memory": true}));
            let response = json!({"jsonrpc": "2.0", "id": request["id"], "result": metrics});
            input.get_mut().write_all(&frame(&response)).unwrap();
            if metrics.memory.is_some() {
                break;
            }
        }
    });
    let result = sample(&mut client, "After edits", 2, timeout);
    close.shutdown(Shutdown::Both).unwrap();
    worker.join().unwrap();
    result
}

#[test]
fn checkpoint_rejects_each_incorrect_server_state() {
    let memory = Memory {
        rss_bytes: LSP_LIMIT - 1,
        peak_rss_bytes: None,
        queries: Vec::new(),
    };
    for (availability, files, open) in [
        ("Parsed", FILES, 2),
        ("FullSemantic", FILES - 1, 2),
        ("FullSemantic", FILES, 1),
    ] {
        let error = sample_with(
            availability,
            files,
            open,
            Some(memory.clone()),
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "After edits: expected {FILES} files and 2 open documents at FullSemantic, \
                 got {files} files and {open} open documents at {availability}"
            )
        );
    }
}

#[test]
fn checkpoint_fails_when_valid_metrics_never_include_memory() {
    let error =
        sample_with("FullSemantic", FILES, 2, None, Duration::from_millis(180)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "After edits: no memory sample from server"
    );
}

#[test]
fn checkpoint_renders_budget_and_attribution_over_all_queries() {
    let memory = Memory {
        rss_bytes: LSP_LIMIT,
        peak_rss_bytes: Some(LSP_LIMIT + 10),
        queries: (0..=RANKED_QUERIES)
            .map(|index| QueryMemory {
                query: format!("query_{index}"),
                memos: index + 1,
                bytes: 7,
            })
            .collect(),
    };
    let sample = sample_with(
        "FullSemantic",
        FILES,
        2,
        Some(memory),
        Duration::from_secs(2),
    )
    .unwrap();
    let (rendered, passed) = render_checkpoint("After edits", &sample).unwrap();
    assert!(!passed);
    assert!(rendered.starts_with("\n### After edits\n\n**FAIL** Server RSS: 2000000000 bytes"));
    assert!(rendered.contains("Server peak through this checkpoint: 2000000010 bytes."));
    assert!(rendered.contains("77 bytes. Unattributed RSS: 1999999923 bytes."));
    assert!(rendered.contains("| Query | Memos | Bytes |\n| --- | ---: | ---: |"));
    assert!(rendered.contains("| `query_9` | 10 | 7 |"));
    assert!(!rendered.contains("`query_10`"));
}

#[test]
fn a_reference_pair_is_a_java_class_and_its_kotlin_caller() {
    let [(java, java_text), (kotlin, kotlin_text)] = reference_pair(7, 3);
    assert_eq!(
        (java.as_str(), kotlin.as_str()),
        ("Java03.java", "Kotlin03.kt")
    );
    assert_eq!(
        java_text,
        "package bench.p007;\npublic class Java03 {\n    public int value(int x) { return x + 3; }\n}\n"
    );
    assert_eq!(
        kotlin_text,
        "package bench.p007\nclass Kotlin03 {\n    fun value(x: Int): Int = Java03().value(x)\n}\n"
    );
    // The first pair holds the values the edits replace.
    let [(_, java), (_, kotlin)] = reference_pair(0, 0);
    assert!(java.contains("return x + 0;"));
    assert!(kotlin.contains("Java00().value(x)"));
    assert_eq!(edited_value("java", 5), "return x + 5;");
    assert_eq!(edited_value("kotlin", 5), "Java00().value(x + 5)");
}

#[test]
fn a_cancelled_diagnostic_pull_is_asked_again_while_time_remains() {
    for (result, retry, expected) in [
        (Ok(json!({"kind": "full"})), false, Some(true)),
        (Ok(json!({"kind": "unchanged"})), true, None),
        (Err(json!({"code": -32801})), true, Some(false)),
        (Err(json!({"code": -32802})), true, Some(false)),
        (Err(json!({"code": -32802})), false, None),
        (Err(json!({"code": -32603})), true, None),
        (Err(json!({})), true, None),
    ] {
        assert_eq!(
            diagnostics_answered(&result, retry).ok(),
            expected,
            "{result:?}, retry {retry}"
        );
    }
}

#[test]
fn a_batch_peak_counts_only_a_successful_check_of_every_file() {
    let analyzed = format!("Analyzed {FILES} file(s), 1 line(s)\n");
    let peak = "123 maximum resident set size\n";
    assert_eq!(
        batch_peak(true, "exit 0", &format!("{analyzed}{peak}")).unwrap(),
        123
    );
    for (case, success, stderr, message) in [
        (
            "failed",
            false,
            format!("{analyzed}{peak}"),
            "exited with exit 1",
        ),
        (
            "partial",
            true,
            format!("Analyzed 2 file(s),\n{peak}"),
            "did not analyze all",
        ),
        ("no peak", true, analyzed, "missing batch peak RSS"),
    ] {
        let error = batch_peak(success, "exit 1", &stderr).unwrap_err();
        assert!(error.to_string().contains(message), "{case}: {error}");
    }
}

#[test]
fn a_settled_server_without_a_reading_yet_is_asked_again() {
    let metrics = |memory| Metrics {
        availability: "FullSemantic".to_owned(),
        files: FILES,
        open_documents: 0,
        semantic_token_documents: 0,
        library_documents: 0,
        working_set: Vec::new(),
        work_counts: Default::default(),
        phase_times_ms: None,
        memory,
    };
    assert_eq!(settled_memory(metrics(None), "p", 0).unwrap(), None);
    let memory = Memory {
        rss_bytes: 1,
        peak_rss_bytes: None,
        queries: Vec::new(),
    };
    assert_eq!(
        settled_memory(metrics(Some(memory.clone())), "p", 0).unwrap(),
        Some(memory)
    );
    assert!(settled_memory(metrics(None), "p", 1).is_err());
}

#[test]
fn a_record_without_readings_still_holds_every_budgeted_figure() {
    let measured = record("t", Conditions::current("release", None, true), Vec::new());
    let project = &measured.projects[0];
    assert_eq!(project.name, "reference workspace (50000 files)");
    assert_eq!(project.figures.len(), 4);
    assert!(project.figures.iter().all(|f| !f.meets_budget()));
}
