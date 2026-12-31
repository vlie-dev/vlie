// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::sample::METHODS;
use super::*;
use crate::facts::Facts;

/// A corpus under a directory named `build` still has files to measure;
/// only a `build` directory inside the project is skipped.
#[test]
fn a_measured_file_skips_only_the_projects_own_build_directory() {
    let tmp = std::env::temp_dir().join(format!("vlie-bench-{}", std::process::id()));
    let project = tmp.join("build/project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(project.join("build")).unwrap();
    std::fs::write(project.join("src/A.java"), "class A {}\n").unwrap();
    std::fs::write(project.join("build/B.java"), "class B {}\nclass C {}\n").unwrap();

    let found = measured_file(&project, "java").unwrap();
    std::fs::remove_dir_all(&tmp).unwrap();

    assert_eq!(found, Some(project.join("src/A.java")));
}

/// A project the command names fails the run when it isn't there, before
/// anything is measured, also beside one that is. A probe is left out, and the
/// gate reports the failure in its record.
#[test]
fn a_missing_project_the_command_names_fails_the_run() {
    let tmp = tempfile::tempdir().unwrap();
    let present = tmp.path().join("present");
    std::fs::create_dir(&present).unwrap();
    let missing = tmp.path().join("missing");
    let args = |project: Option<&str>, dir: Vec<PathBuf>, workspace: Option<PathBuf>| LspArgs {
        project: project.map(str::to_string),
        corpus: None,
        workspace,
        dir,
        runs: 1,
        positions: 1,
        max_unresolved: 0,
        label: None,
        gate: false,
    };
    let found = |args: LspArgs| targets(&args, tmp.path()).map(|found| found.len());

    assert_eq!(found(args(Some("present"), vec![], None)).unwrap(), 1);
    for named in [
        args(Some("missing"), vec![], None),
        args(None, vec![present.clone(), missing.clone()], None),
        args(None, vec![present.clone()], Some(missing)),
    ] {
        let error = found(named).unwrap_err();
        assert!(error.to_string().contains("missing"), "{error}");
    }
    assert_eq!(
        found(args(None, vec![], None)).unwrap(),
        probe::PROBES.len()
    );
    let gated = LspArgs {
        gate: true,
        ..args(Some("missing"), vec![], None)
    };
    assert_eq!(found(gated).unwrap(), 1);
}

/// The server's configuration request takes one value per item asked.
#[test]
fn a_configuration_request_is_answered_per_item() {
    let request = json!({
        "id": 3,
        "method": "workspace/configuration",
        "params": {"items": [{"section": "vlie"}, {"section": "java"}]}
    });
    assert_eq!(reply_to(&request), json!([null, null]));
    let other = json!({"id": 4, "method": "window/workDoneProgress/create"});
    assert_eq!(reply_to(&other), Value::Null);
}

#[test]
fn a_file_uri_is_absolute_and_encoded() {
    let dir = std::env::temp_dir().join("vlie bench dir");
    std::fs::create_dir_all(&dir).unwrap();
    let uri = file_uri(&dir);
    assert!(uri.starts_with("file:///"), "{uri}");
    assert!(uri.ends_with("vlie%20bench%20dir"), "{uri}");
}

/// The private-symbol request asks only where the measured file uses a
/// private member or a local, against 20 ms (REQ-3900).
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
            "unresolved": 0, "max_unresolved": 0}),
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

#[test]
fn a_percentile_is_the_sample_at_its_rank() {
    let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
    assert_eq!(percentile(&samples, 0.5), 3.0);
    assert_eq!(percentile(&samples, 0.95), 5.0);
}

/// REQ-3949: the keystroke count puts the p95 below the slowest sample, so
/// one outlier doesn't move it.
#[test]
fn a_keystroke_p95_is_not_the_slowest_sample() {
    const { assert!(KEYSTROKES >= 20) };
    let mut samples: Vec<f64> = (1..=KEYSTROKES).map(|rank| rank as f64).collect();
    samples.reverse();
    let p95 = percentile(&samples, 0.95);
    assert_eq!(p95, 24.0);
    samples[0] = 1_000.0;
    assert_eq!(percentile(&samples, 0.95), p95);
}

/// One lookup that errs, finds nothing or answers elsewhere leaves the record
/// with its count and no private-references latency (REQ-3900).
#[test]
fn a_failed_private_lookup_leaves_no_private_latency_in_the_record() {
    let uri = "file:///p/A.java";
    let here = json!({"line": 6, "character": 8});
    let place = |uri: &str, line: u32| {
        json!({"uri": uri, "range": {"start": {"line": line, "character": 8},
            "end": {"line": line, "character": 9}}})
    };
    let found = Ok(json!([place(uri, 6), place(uri, 7)]));
    let figures_after = |answer: &std::result::Result<Value, Value>| {
        let mut run = Run {
            sampled: Sampled::default(),
            cold_start: 0.0,
            warm_up: 0.0,
            index: 0.0,
            keystrokes: vec![0.0],
            tokens: Vec::new(),
            soak: vec![],
            failures: vec![],
        };
        let request = (PRIVATE_REFERENCES, Class::PrivateReferences);
        run.sampled.keep(request, 0.001, &found, uri, &here);
        run.sampled.keep(request, 0.001, answer, uri, &here);
        ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "p".to_string(),
            figures: figures(&[run], "java", false),
        }
    };
    let failed = |record: &ProjectRecord| record.figure(FAILED_LOOKUPS).unwrap().samples.clone();
    let p95 = format!("p95 {PRIVATE_REFERENCES}");

    let good = figures_after(&found);
    assert_eq!(failed(&good), [0.0]);
    assert!(good.figure(&p95).is_some());

    for answer in [
        Err(json!({"code": -32603})),
        Ok(Value::Null),
        Ok(json!([])),
        Ok(json!([place("file:///p/B.java", 6)])),
        Ok(json!([place(uri, 6), place("file:///p/B.java", 6)])),
        Ok(json!([place(uri, 7)])),
    ] {
        let record = figures_after(&answer);
        assert_eq!(failed(&record), [1.0], "{answer:?}");
        assert!(record.figure(&p95).is_none(), "{answer:?}");
    }
}

#[test]
fn strict_latency_budgets_exclude_their_bound() {
    let admits = |class: Class, p95| class.budget().unwrap().admits(p95);
    assert!(admits(Class::PrivateReferences, 0.019_999));
    assert!(!admits(Class::PrivateReferences, 0.020));
    assert!(!admits(Class::Formatting, 0.100));
    assert!(admits(Class::Syntax, 0.020));
    assert_eq!(Class::Workspace.budget(), None);
}

/// A record names each budget beside its figure, a session that failed
/// included, so its reader needs no table of budgets to see what is missing.
#[test]
fn a_failed_session_keeps_its_budgeted_figures() {
    let record = |language| ProjectRecord {
        language: None,
        invalid_reason: None,
        name: "p".to_string(),
        figures: figures(&[], language, true),
    };
    let java = record("java");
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
    ] {
        assert_eq!(java.figure(name).unwrap().budget, None, "{name}");
    }
    // No Kotlin file is asked for private references, so none is missing.
    assert!(
        record("kt")
            .figure(&format!("p95 {PRIVATE_REFERENCES}"))
            .is_none()
    );
}

/// A session with these figures of its soak.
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

/// The RSS windows of a soak that starts at `first` bytes and ends at `last`.
fn windows(first: f64, last: f64) -> Vec<Figure> {
    (1..=10)
        .map(|window| {
            let rss = if window == 10 { last } else { first };
            Figure::new(format!("soak RSS window {window}"), Unit::Bytes, vec![rss])
        })
        .collect()
}

/// A soak that stopped early keeps the windows it finished, and the record
/// says which ones and which growth are missing. A run without a gate has no
/// soak to miss.
#[test]
fn a_partial_soak_keeps_its_budgeted_figures() {
    let run = soaked(vec![
        Figure::new("soak RSS window 1", Unit::Bytes, vec![1_000.0]),
        Figure::new("soak completion p95 window 1", Unit::Seconds, vec![0.01])
            .with_budget(Bound::at_most(0.050)),
    ]);
    for language in ["java", "kt"] {
        let figures = figures(std::slice::from_ref(&run), language, true);
        let soak = figures
            .iter()
            .filter(|figure| figure.name.starts_with("soak ") && figure.budget.is_some());
        let soak: Vec<_> = soak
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

/// The soak's growth is the last window's share over the first, and a missing
/// window leaves it without a sample.
#[test]
fn soak_growth_compares_the_last_window_with_the_first() {
    let growth_of = |last: f64| gate::growth(&windows(1_000.0, last)).unwrap();
    let growth = growth_of(1_100.0);
    assert_eq!(
        (growth.unit, growth.measured()),
        (Unit::Percent, Some(10.0))
    );
    assert_eq!(growth.budget, Some(Bound::at_most(10.0)));
    assert!(growth.meets_budget());
    assert!(!growth_of(1_101.0).meets_budget());
    assert_eq!(growth_of(900.0).measured(), Some(-10.0));

    let mut missing = windows(1_000.0, 1_000.0);
    missing.remove(4);
    assert_eq!(gate::growth(&missing), None);
}

/// Each session's growth is a sample of its own, and the windows of a session
/// that stopped early take no part in that of another one.
#[test]
fn soak_growth_is_measured_in_each_session() {
    let complete = |first: f64, last: f64| soaked(windows(first, last));
    let partial = || soaked(windows(100.0, 100.0)[..3].to_vec());
    let record = |runs: &[Run]| ProjectRecord {
        language: None,
        invalid_reason: None,
        name: "p".to_string(),
        figures: figures(runs, "java", true),
    };
    for (runs, expected) in [
        (
            vec![complete(1_000.0, 1_050.0), complete(2_000.0, 2_400.0)],
            vec![5.0, 20.0],
        ),
        (vec![partial(), complete(1_000.0, 1_050.0)], vec![5.0]),
        (vec![complete(1_000.0, 1_050.0), partial()], vec![5.0]),
        (vec![partial(), partial()], vec![]),
    ] {
        let record = record(&runs);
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

/// Semantic tokens are measured on the file of the asked language nearest
/// 1,000 lines, at most 100 lines off, ties broken by path.
#[test]
fn a_tokens_file_is_the_one_nearest_a_thousand_lines() {
    let root = std::env::temp_dir().join(format!("vlie-bench-tokens-{}", std::process::id()));
    for language in ["java", "kt"] {
        let picked = |case: &str, files: &[(&str, usize)]| {
            let project = root.join(language).join(case);
            std::fs::create_dir_all(&project).unwrap();
            for (name, lines) in files {
                let text = "//\n".repeat(*lines);
                std::fs::write(project.join(format!("{name}.{language}")), text).unwrap();
            }
            tokens::nearest(&source_files(&project, language).unwrap())
                .map(|file| file.file_stem().unwrap().to_string_lossy().into_owned())
        };

        assert_eq!(picked("outside", &[("Short", 899), ("Long", 1_101)]), None);
        assert_eq!(picked("low", &[("Low", 900)]).as_deref(), Some("Low"));
        assert_eq!(picked("high", &[("High", 1_100)]).as_deref(), Some("High"));
        let near = [("A", 940), ("Near", 1_040), ("Z", 3_000)];
        assert_eq!(picked("near", &near).as_deref(), Some("Near"));
        let tie = [("B", 990), ("A", 1_010)];
        assert_eq!(picked("tie", &tie).as_deref(), Some("A"));
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// Each semantic-tokens row gets its own p50 and p95 in every run, and a row
/// with no sample gets no figure.
#[test]
fn token_samples_aggregate_per_row_and_run() {
    let run = |scale: f64| Run {
        sampled: Sampled::default(),
        cold_start: 0.0,
        warm_up: 0.0,
        index: 0.0,
        keystrokes: vec![0.0],
        soak: vec![],
        failures: vec![],
        tokens: [3.0, 1.0, 2.0]
            .iter()
            .flat_map(|took| {
                [
                    (tokens::FULL_COLD, took * scale),
                    (tokens::DELTA_WARM, took * scale / 10.0),
                ]
            })
            .collect(),
    };
    let record = ProjectRecord {
        language: None,
        invalid_reason: None,
        name: "p".to_string(),
        figures: figures(&[run(1.0), run(10.0)], "java", false),
    };
    let samples = |label: &str, row: &str| {
        record
            .figure(&format!("{label} {row}"))
            .map(|figure| figure.samples.clone())
    };

    assert_eq!(samples("p50", tokens::FULL_COLD), Some(vec![2.0, 20.0]));
    assert_eq!(samples("p95", tokens::FULL_COLD), Some(vec![3.0, 30.0]));
    assert_eq!(samples("p50", tokens::DELTA_WARM), Some(vec![0.2, 2.0]));
    for &(row, _) in tokens::ROWS {
        let sampled = row == tokens::FULL_COLD || row == tokens::DELTA_WARM;
        assert_eq!(samples("p95", row).is_some(), sampled, "{row}");
    }
}

#[test]
fn short_document_selection_enforces_the_thousand_line_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (name, lines) in [
        ("too-long.java", 1001),
        ("target.java", 1000),
        ("short.java", 999),
    ] {
        std::fs::write(dir.join(name), "// line\n".repeat(lines)).unwrap();
    }
    assert_eq!(
        largest_up_to(&source_files(dir, "java").unwrap(), SHORT_DOCUMENT_LINES),
        Some(dir.join("target.java").as_path())
    );
}

/// A source or a directory that can't be read fails the selection, which
/// would otherwise measure another file or report that none is eligible. A
/// file that isn't UTF-8 is none a session could open.
#[test]
fn a_selection_that_misses_a_source_fails() {
    use std::io::{Error, ErrorKind};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for language in ["java", "kt"] {
        for name in ["A", "B"] {
            std::fs::write(dir.join(format!("{name}.{language}")), "// line\n").unwrap();
        }
        let failing = |kind: ErrorKind| {
            sources::source_files_with(dir, language, |path| {
                if path.file_stem().is_some_and(|name| name == "B") {
                    Err(Error::from(kind))
                } else {
                    std::fs::read_to_string(path)
                }
            })
        };
        let error = failing(ErrorKind::PermissionDenied).unwrap_err();
        assert!(format!("{error:#}").contains(&format!("B.{language}")));
        assert_eq!(
            failing(ErrorKind::InvalidData).unwrap(),
            [(1, dir.join(format!("A.{language}")))]
        );
        assert!(measured_file(&dir.join("missing"), language).is_err());
        assert_eq!(
            tokens::nearest(&source_files(dir, language).unwrap()),
            None
        );
    }
}

/// Both readiness pulls must survive a revision cancellation.
#[test]
fn readiness_retries_cancelled_documents() {
    use std::io::{BufReader, Write};

    use crate::lsp_client::tests::{connected, frame, read_frame};

    let (mut client, mut server) = connected();
    let uris = ["file:///measured.java", "file:///short.kt"];
    let thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        for uri in uris {
            for cancelled in [true, false] {
                let request = read_frame(&mut reader).unwrap();
                assert_eq!(request["method"], "textDocument/diagnostic");
                assert_eq!(request["params"]["textDocument"]["uri"], uri);
                let mut answer = json!({"jsonrpc": "2.0", "id": request["id"]});
                if cancelled {
                    answer["error"] = json!({"code": -32802, "message": "new revision"});
                } else {
                    answer["result"] = json!({"kind": "full", "items": []});
                }
                server.write_all(&frame(&answer)).unwrap();
            }
        }
    });
    for uri in uris {
        let answer = readiness(&mut client, uri, Duration::from_secs(5)).unwrap();
        assert_eq!(answer.result.unwrap()["kind"], "full");
    }
    thread.join().unwrap();
}

#[test]
fn readiness_fails_on_persistent_cancellation_or_other_errors() {
    use std::io::{BufReader, Write};

    use crate::lsp_client::tests::{connected, frame, read_frame};

    for uri in ["file:///measured.java", "file:///short.kt"] {
        for code in [-32802, -32603] {
            let (mut client, mut server) = connected();
            let thread = std::thread::spawn(move || {
                server
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(server.try_clone().unwrap());
                while let Some(request) = read_frame(&mut reader) {
                    let answer = json!({"jsonrpc": "2.0", "id": request["id"],
                        "error": {"code": code, "message": "readiness refused"}});
                    if server.write_all(&frame(&answer)).is_err() {
                        break;
                    }
                    if code != -32802 {
                        break;
                    }
                }
            });
            // The cancellations last the whole wait, in which a busy machine
            // still answers once. Any other error ends it at once.
            let timeout = Duration::from_secs(if code == -32802 { 1 } else { 30 });
            let start = Instant::now();
            let error = readiness(&mut client, uri, timeout).unwrap_err();
            assert!(start.elapsed() < Duration::from_secs(5));
            assert!(error.to_string().contains("readiness refused"), "{error}");
            assert!(error.to_string().contains(&code.to_string()), "{error}");
            drop(client);
            thread.join().unwrap();
        }
    }
}

#[test]
fn run_rejects_zero_runs_and_zero_positions() {
    let base = |runs, positions, gate| LspArgs {
        project: Some("hikaricp".into()),
        corpus: None,
        workspace: None,
        dir: Vec::new(),
        runs,
        positions,
        max_unresolved: 0,
        label: None,
        gate,
    };
    assert!(
        run(base(0, 1, false))
            .unwrap_err()
            .to_string()
            .contains("--runs")
    );
    assert!(
        run(base(1, 0, false))
            .unwrap_err()
            .to_string()
            .contains("--positions")
    );
    assert!(
        run(base(2, 1, true))
            .unwrap_err()
            .to_string()
            .contains("--runs 1")
    );
}

/// The keystrokes sent: each space typed is deleted again.
const TYPED: usize = KEYSTROKES.next_multiple_of(2);

/// REQ-9883: `bench lsp` keystrokes must target a line inside a method or
/// function body so the server exercises incremental body reparsing even when
/// the file's midpoint line lies on a declaration, comment, or blank line.
#[test]
fn keystrokes_edit_inside_a_body_for_incremental_reparse() {
    use std::io::{BufReader, Write};

    use rowan::{TextRange, TextSize};
    use vlie_parser::{Language, ParseMode, TextEdit};

    use crate::lsp_client::tests::{connected, frame, read_frame};

    let java = concat!(
        "class MidpointOutsideBody {\n",
        "    int first() {\n",
        "        int a = 1;\n",
        "        return a;\n",
        "    }\n",
        "\n",
        "    // Midpoint declaration outside any method body.\n",
        "    private int field = 42;\n",
        "\n",
        "    int second() {\n",
        "        int b = 2;\n",
        "        return b;\n",
        "    }\n",
        "}\n",
    );
    let kotlin = concat!(
        "class MidpointOutsideBody {\n",
        "    fun first(): Int {\n",
        "        val a = 1\n",
        "        return a\n",
        "    }\n",
        "\n",
        "    // Midpoint declaration outside any function body.\n",
        "    fun expr(): Int = 42\n",
        "\n",
        "    fun second(): Int {\n",
        "        val b = 2\n",
        "        return b\n",
        "    }\n",
        "}\n",
    );

    for (uri, language_id, language, text) in [
        (
            "file:///MidpointOutsideBody.java",
            "java",
            Language::Java,
            java,
        ),
        (
            "file:///MidpointOutsideBody.kt",
            "kotlin",
            Language::Kotlin,
            kotlin,
        ),
    ] {
        let (mut client, mut server) = connected();
        let thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(server.try_clone().unwrap());
            let mut changes = Vec::new();
            while let Some(message) = read_frame(&mut reader) {
                if message["method"] == "textDocument/didChange" {
                    changes.push(message["params"]["contentChanges"][0].clone());
                } else if message["method"] == "textDocument/foldingRange" {
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": []
                    });
                    server.write_all(&frame(&reply)).unwrap();
                    if changes.len() == TYPED {
                        break;
                    }
                }
            }
            changes
        });

        client.open(uri, language_id, text).unwrap();
        let samples = keystrokes(&mut client, uri, text).unwrap();
        assert_eq!(samples.len(), KEYSTROKES, "{uri}");
        drop(client);
        let changes = thread.join().unwrap();
        assert_eq!(changes.len(), TYPED, "{uri}");

        let line_offset = |src: &str, line: usize, character: usize| -> TextSize {
            let start = if line == 0 {
                0
            } else {
                src.match_indices('\n')
                    .nth(line - 1)
                    .map_or(src.len(), |(idx, _)| idx + 1)
            };
            TextSize::try_from(start + character).unwrap()
        };

        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parsed = vlie_parser::parse_text("", text, language, mode);
            let mut green = parsed.green().clone();
            let mut errors = parsed.errors.to_vec();
            let mut tokens = vlie_parser::token_cache::TokenCache::new(language, text.into());
            for (idx, change) in changes.iter().enumerate() {
                let current = tokens.snapshot().source_arc().clone();
                let start = line_offset(
                    &current,
                    change["range"]["start"]["line"].as_u64().unwrap() as usize,
                    change["range"]["start"]["character"].as_u64().unwrap() as usize,
                );
                let end = line_offset(
                    &current,
                    change["range"]["end"]["line"].as_u64().unwrap() as usize,
                    change["range"]["end"]["character"].as_u64().unwrap() as usize,
                );
                let inserted = change["text"].as_str().unwrap();
                let edit = TextEdit::new(TextRange::new(start, end), inserted);
                let next: std::sync::Arc<str> =
                    vlie_parser::apply_edits(&current, std::slice::from_ref(&edit)).into();
                let token_edit = vlie_parser::token_cache::Edit::of(&edit).unwrap();
                tokens.edit(next, &[token_edit]);
                let reparsed = vlie_parser::incremental_reparse(
                    &green,
                    &errors,
                    &current,
                    &edit,
                    tokens.snapshot(),
                    mode,
                );
                let (new_green, new_errors) = reparsed.unwrap_or_else(|| {
                    panic!(
                        "{uri} ({mode:?}) keystroke {idx} at {:?} declined incremental body reparse",
                        change["range"]
                    )
                });
                green = new_green;
                errors = new_errors;
            }
            // The later requests ask at positions of the text on disk.
            assert_eq!(&**tokens.snapshot().source_arc(), text, "{uri}");
        }
    }
}

/// REQ-9883: `keystrokes` warms `textDocument/foldingRange` once before its
/// first timed `didChange`, targets a body line in Kotlin Script as well as
/// Java and Kotlin, and falls back to the midpoint when a file has no bodies.
#[test]
fn keystrokes_warms_document_and_handles_kotlin_script_and_bodyless_files() {
    use std::io::{BufReader, Write};

    use crate::lsp_client::tests::{connected, frame, read_frame};

    let script = concat!(
        "fun first(): Int {\n",
        "    val a = 1\n",
        "    return a\n",
        "}\n",
        "\n",
        "// Script top-level midpoint outside any function body.\n",
        "val topLevel = 42\n",
        "\n",
        "fun second(): Int {\n",
        "    val b = 2\n",
        "    return b\n",
        "}\n",
    );
    let bodyless = concat!(
        "interface Constants {\n",
        "    int A = 1;\n",
        "    int B = 2;\n",
        "    int C = 3;\n",
        "}\n",
    );

    let script_line = keystroke_line("file:///build.gradle.kts", script);
    assert_ne!(
        script_line,
        script.lines().count() / 2,
        "Kotlin Script keystroke line must move off the top-level midpoint"
    );
    let script_at = rowan::TextSize::try_from(
        script
            .match_indices('\n')
            .nth(script_line - 1)
            .map_or(0, |(idx, _)| idx + 1),
    )
    .unwrap();
    let script_edit = vlie_parser::TextEdit::new(rowan::TextRange::empty(script_at), " ");
    let script_after: std::sync::Arc<str> =
        vlie_parser::apply_edits(script, std::slice::from_ref(&script_edit)).into();
    let mut script_tokens = vlie_parser::token_cache::TokenCache::new(
        vlie_parser::Language::KotlinScript,
        script.into(),
    );
    let script_token_edit = vlie_parser::token_cache::Edit::of(&script_edit).unwrap();
    script_tokens.edit(script_after, &[script_token_edit]);
    for mode in [vlie_parser::ParseMode::Full, vlie_parser::ParseMode::Diet] {
        let parsed = vlie_parser::parse_text("", script, vlie_parser::Language::KotlinScript, mode);
        assert!(
            vlie_parser::incremental_reparse(
                parsed.green(),
                &parsed.errors,
                script,
                &script_edit,
                script_tokens.snapshot(),
                mode,
            )
            .is_some(),
            "Kotlin Script line {script_line} must reparse incrementally in {mode:?}"
        );
    }
    assert_eq!(
        keystroke_line("file:///Constants.java", bodyless),
        bodyless.lines().count() / 2
    );

    let (mut client, mut server) = connected();
    let thread = std::thread::spawn(move || {
        let mut reader = BufReader::new(server.try_clone().unwrap());
        let mut methods = Vec::new();
        let mut changes = 0usize;
        while let Some(message) = read_frame(&mut reader) {
            let Some(method) = message["method"].as_str() else {
                continue;
            };
            methods.push(method.to_string());
            if method == "textDocument/didChange" {
                changes += 1;
            } else if method == "textDocument/foldingRange" {
                let reply = json!({
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": []
                });
                server.write_all(&frame(&reply)).unwrap();
                if changes == TYPED {
                    break;
                }
            }
        }
        methods
    });

    let uri = "file:///build.gradle.kts";
    client.open(uri, "kotlin", script).unwrap();
    let samples = keystrokes(&mut client, uri, script).unwrap();
    assert_eq!(samples.len(), KEYSTROKES);
    drop(client);
    let methods = thread.join().unwrap();
    assert_eq!(methods[0], "textDocument/didOpen");
    assert_eq!(
        methods[1], "textDocument/foldingRange",
        "must warm foldingRange before the first didChange: {methods:?}"
    );
    assert_eq!(methods[2], "textDocument/didChange");
    assert_eq!(methods[3], "textDocument/foldingRange");
    assert_eq!(methods.len(), 1 + 1 + 2 * TYPED);
}
