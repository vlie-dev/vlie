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
    assert_eq!(class.budget(), Some(0.020));
}

#[test]
fn a_percentile_is_the_sample_at_its_rank() {
    let samples = [5.0, 1.0, 3.0, 2.0, 4.0];
    assert_eq!(percentile(&samples, 0.5), 3.0);
    assert_eq!(percentile(&samples, 0.95), 5.0);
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
            figures: figures(&[run]),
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
    assert!(!Class::PrivateReferences.over(0.019_999));
    assert!(Class::PrivateReferences.over(0.020));
    assert!(Class::Formatting.over(0.100));
    assert!(!Class::Syntax.over(0.020));
    assert!(!Class::Workspace.over(60.0));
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
            tokens::tokens_file(&project, language)
                .unwrap()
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
        figures: figures(&[run(1.0), run(10.0)]),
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
        measured_file_up_to(dir, "java", SHORT_DOCUMENT_LINES).unwrap(),
        Some(dir.join("target.java"))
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
        assert_eq!(tokens::tokens_file(dir, language).unwrap(), None);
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
