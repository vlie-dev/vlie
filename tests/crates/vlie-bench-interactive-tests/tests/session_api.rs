// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public interactive benchmark sampling, record, and gate contracts.

use vlie_test_support as _;

mod session {
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use vlie_bench_harness::facts::{Facts, schema::Pos};
    use vlie_bench_harness::record::{Bound, Figure, ProjectRecord, Unit};
    use vlie_bench_interactive::lsp::sample::{
        FAILED_LOOKUPS, METHODS, PRIVATE_REFERENCES, Sampled,
    };
    use vlie_bench_interactive::lsp::sources::{largest_up_to, source_files};
    use vlie_bench_interactive::lsp::{
        Class, LspArgs, Run, SHORT_DOCUMENT_LINES, figures, gate, measured_file, readiness,
        sources, targets, tokens,
    };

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
            checks_only: false,
            gate: false,
        };
        const TEST_PROBES: &[&str] = &["disruptor", "hikaricp", "vavr"];
        let found =
            |args: LspArgs| targets(&args, tmp.path(), TEST_PROBES).map(|found| found.len());

        assert_eq!(found(args(Some("present"), vec![], None)).unwrap(), 1);
        for named in [
            args(Some("missing"), vec![], None),
            args(None, vec![present.clone(), missing.clone()], None),
            args(None, vec![present], Some(missing)),
        ] {
            let error = found(named).unwrap_err();
            assert!(error.to_string().contains("missing"), "{error}");
        }
        assert_eq!(found(args(None, vec![], None)).unwrap(), TEST_PROBES.len());
        let gated = LspArgs {
            gate: true,
            ..args(Some("missing"), vec![], None)
        };
        assert_eq!(found(gated).unwrap(), 1);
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
        let failed =
            |record: &ProjectRecord| record.figure(FAILED_LOOKUPS).unwrap().samples.clone();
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
            assert_eq!(tokens::nearest(&source_files(dir, language).unwrap()), None);
        }
    }

    /// Both readiness pulls must survive a revision cancellation.
    #[test]
    fn readiness_retries_cancelled_documents() {
        use std::io::{BufReader, Write};

        use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};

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

        use vlie_bench_harness_tests::lsp::{connected, frame, read_frame};

        for uri in ["file:///measured.java", "file:///short.kt"] {
            for code in [-32802, -32603] {
                let (mut client, mut server) = connected();
                let thread = std::thread::spawn(move || {
                    server
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut reader = BufReader::new(server.try_clone().unwrap());
                    let mut count = 0;
                    while let Some(request) = read_frame(&mut reader) {
                        count += 1;
                        let answer = json!({"jsonrpc": "2.0", "id": request["id"],
                            "error": {"code": code, "message": "readiness refused"}});
                        if server.write_all(&frame(&answer)).is_err() {
                            break;
                        }
                        if code != -32802 {
                            break;
                        }
                    }
                    count
                });
                // The cancellations last the whole wait, in which a busy machine
                // still answers once. Any other error ends it at once.
                let timeout = Duration::from_secs(30);
                let start = Instant::now();
                let mut ticks = 0;
                let error = vlie_bench_interactive::lsp::readiness_with_clock(
                    &mut client,
                    uri,
                    timeout,
                    || {
                        ticks += 1;
                        if ticks >= 5 { start + timeout } else { start }
                    },
                )
                .unwrap_err();
                assert!(error.to_string().contains("readiness refused"), "{error}");
                assert!(error.to_string().contains(&code.to_string()), "{error}");
                drop(client);
                assert_eq!(thread.join().unwrap(), if code == -32802 { 2 } else { 1 });
            }
        }
    }
}

mod sample {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};

    use anyhow::Result;
    use serde_json::{Value, json};
    use vlie_bench_harness::lsp_client::Client;
    use vlie_bench_interactive::lsp::sample::{identifiers, position, sample, word_at};

    /// A server over a socket that answers hover with an error when `fail`
    /// is set, and every other request with null.
    fn server(fail: bool) -> Client {
        test_server(move |request| {
            if fail && request["method"] == "textDocument/hover" {
                Err(json!({"code": -32603, "message": "failed"}))
            } else {
                Ok(Value::Null)
            }
        })
    }

    /// Serve deterministic responses to the benchmark client over a socket.
    pub(super) fn test_server(
        mut respond: impl FnMut(&Value) -> Result<Value, Value> + Send + 'static,
    ) -> Client {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        std::thread::spawn(move || {
            let mut input = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if input.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                input.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                if request.get("id").is_none() {
                    continue;
                }
                let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
                match respond(&request) {
                    Ok(value) => reply["result"] = value,
                    Err(error) => reply["error"] = error,
                }
                let reply = reply.to_string();
                let frame = format!("Content-Length: {}\r\n\r\n{reply}", reply.len());
                if stream.write_all(frame.as_bytes()).is_err() {
                    return;
                }
            }
        });
        Client::over(
            client.try_clone().unwrap(),
            client,
            Box::new(|_| Value::Null),
        )
    }

    /// Hover's answers are timed and its error replies only counted, for a
    /// Java and a Kotlin document.
    #[test]
    fn a_hover_error_is_counted_and_never_timed() {
        for (uri, text) in [
            ("file:///Box.java", "class Box { int size; }"),
            ("file:///Crate.kt", "class Crate { val weight = 1 }"),
        ] {
            let asked = identifiers(text, 20).len();
            let answered = sample(&mut server(false), uri, text, 20, &[], Some(uri)).unwrap();
            assert_eq!(answered.samples["textDocument/hover"].len(), asked, "{uri}");
            assert!(answered.errors.is_empty(), "{uri}");

            let failed = sample(&mut server(true), uri, text, 20, &[], Some(uri)).unwrap();
            assert!(!failed.samples.contains_key("textDocument/hover"), "{uri}");
            assert_eq!(failed.errors["textDocument/hover"], asked, "{uri}");
            assert_eq!(
                failed.samples["textDocument/definition"].len(),
                asked,
                "{uri}"
            );
        }
    }

    #[test]
    fn formatting_uses_short_document_and_editor_options() {
        let short = "file:///Short.java";
        let mut client = test_server(move |request| {
            if request["method"] == "textDocument/formatting" {
                assert_eq!(request["params"]["textDocument"]["uri"], short);
                assert_eq!(
                    request["params"]["options"],
                    json!({"tabSize":4,"insertSpaces":true})
                );
                Ok(json!([]))
            } else {
                Ok(Value::Null)
            }
        });
        let result = sample(
            &mut client,
            "file:///Large.java",
            "class Box {}",
            20,
            &[],
            Some(short),
        )
        .unwrap();
        assert_eq!(result.samples["textDocument/formatting"].len(), 5);
    }

    #[test]
    fn identifiers_skip_keywords_and_short_names() {
        let text = "class Box { int size; void put(int n) { size = n; } }";
        let words: Vec<String> = identifiers(text, 10)
            .into_iter()
            .map(|at| word_at(text, at))
            .collect();
        assert_eq!(words, ["Box", "size", "put", "size"]);
    }

    #[test]
    fn a_position_counts_utf16_units() {
        let text = "a\nxé𝄞b";
        assert_eq!(
            position(text, text.find('b').unwrap()),
            json!({"line": 1, "character": 4})
        );
        // An offset inside a multi-byte character snaps down without panicking.
        let inside_emoji = text.find('𝄞').unwrap() + 1;
        assert_eq!(
            position(text, inside_emoji),
            json!({"line": 1, "character": 2})
        );
    }
}

mod tokens {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    use anyhow::Result;
    use serde_json::{Value, json};
    use std::time::Duration;
    use vlie_bench_harness::lsp_client::Client;
    use vlie_bench_interactive::lsp::tokens::{COMPUTE_COLD, ROWS, Samples, computation, sample};

    /// How the scripted server departs from a good one.
    #[derive(Copy, Clone)]
    enum Fault {
        None,
        /// The first diagnostics are cancelled for a newer revision.
        Cancelled,
        /// An error reply to this method.
        Error(&'static str),
        /// This result for this method.
        Answer(&'static str, &'static str),
        /// No line says what a full answer's computation took.
        Unlogged,
    }

    /// The pause between the two halves of every tokens answer.
    const PAUSE: Duration = Duration::from_millis(30);

    /// The next message's body, or `None` once the client hangs up.
    fn read(input: &mut BufReader<TcpStream>) -> Option<Value> {
        let mut length = 0;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        input.read_exact(&mut body).ok()?;
        serde_json::from_slice(&body).ok()
    }

    /// Whether the client sent more while its request is still unanswered.
    fn sent_more(input: &BufReader<TcpStream>) -> bool {
        std::thread::sleep(Duration::from_millis(5));
        let stream = input.get_ref();
        stream.set_nonblocking(true).unwrap();
        let pending = stream.peek(&mut [0]).is_ok_and(|read| read > 0);
        stream.set_nonblocking(false).unwrap();
        pending || !input.buffer().is_empty()
    }

    /// A client of a server that answers each tokens request in two halves with
    /// a new result id, and the messages that server received. A request sent
    /// before the diagnostics are answered is recorded as `early`.
    fn server(fault: Fault) -> (Client, mpsc::Receiver<Value>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        let (log, received) = mpsc::channel();
        std::thread::spawn(move || {
            let mut input = BufReader::new(stream.try_clone().unwrap());
            let mut answered = 0;
            let mut cancels = matches!(fault, Fault::Cancelled);
            while let Some(message) = read(&mut input) {
                let _ = log.send(message.clone());
                if message["id"].is_null() {
                    continue;
                }
                let method = message["method"].as_str().unwrap_or_default();
                let diagnostic = method == "textDocument/diagnostic";
                if diagnostic && sent_more(&input) {
                    let _ = log.send(json!({"method": "early"}));
                }
                answered += 1;
                let id = answered.to_string();
                let result = if method.ends_with("/delta") {
                    json!({"resultId": id, "edits": []})
                } else {
                    json!({"resultId": id, "data": [0, 0, 1, 0, 0]})
                };
                let mut reply = json!({"jsonrpc": "2.0", "id": message["id"], "result": result});
                match fault {
                    Fault::Cancelled if diagnostic && cancels => {
                        cancels = false;
                        reply = json!({"jsonrpc": "2.0", "id": message["id"],
                            "error": {"code": -32802, "message": "a newer revision"}});
                    }
                    Fault::Error(failing) if failing == method => {
                        reply = json!({"jsonrpc": "2.0", "id": message["id"],
                            "error": {"code": -32603, "message": "failed"}});
                    }
                    Fault::Answer(failing, answer) if failing == method => {
                        reply["result"] = serde_json::from_str(answer).unwrap();
                    }
                    _ => {}
                }
                let reply = reply.to_string();
                let frame = format!("Content-Length: {}\r\n\r\n{reply}", reply.len());
                let (head, tail) = frame.as_bytes().split_at(frame.len() - reply.len() / 2);
                if stream.write_all(head).is_err() {
                    return;
                }
                if !diagnostic {
                    std::thread::sleep(PAUSE);
                }
                if stream.write_all(tail).is_err() {
                    return;
                }
                // The line with a full answer's computation time trails it.
                if method == "textDocument/semanticTokens/full" {
                    if matches!(fault, Fault::Unlogged) {
                        return;
                    }
                    let note = json!({"jsonrpc": "2.0", "method": "$/logTrace", "params":
                        {"message": format!("DEBUG semantic tokens {id} computed in 1500 us")}})
                    .to_string();
                    if write!(stream, "Content-Length: {}\r\n\r\n{note}", note.len()).is_err() {
                        return;
                    }
                }
            }
        });
        let client = Client::over(
            client.try_clone().unwrap(),
            client,
            Box::new(|_| Value::Null),
        );
        (client, received)
    }

    /// Sample `rounds` rounds of a 200-line file of `language`, with the
    /// messages the server received.
    fn run(language: &str, fault: Fault, rounds: usize) -> (Result<Samples>, Vec<Value>) {
        let file = std::env::temp_dir().join(format!(
            "vlie-bench-sequence-{}-{:?}.{language}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&file, "//\n".repeat(200)).unwrap();
        let (mut client, received) = server(fault);
        let samples = sample(&mut client, &file, "", rounds);
        std::fs::remove_file(&file).unwrap();
        let log = if samples.is_ok() {
            let mut log = Vec::new();
            loop {
                let message = received.recv_timeout(Duration::from_secs(5)).unwrap();
                let closed = message["method"] == "textDocument/didClose";
                log.push(message);
                if closed {
                    break;
                }
            }
            log
        } else {
            received.try_iter().collect()
        };
        (samples, log)
    }

    /// A round is three one-space edits, each followed by its diagnostics, with
    /// cold then warm full, delta and range requests, each timed to its last
    /// byte, and each delta naming the answer before it.
    #[test]
    fn a_round_edits_waits_for_diagnostics_and_chains_result_ids() {
        for (language, id) in [("java", "java"), ("kt", "kotlin")] {
            let (samples, log) = run(language, Fault::None, 2);
            let samples = samples.unwrap();
            let rows: Vec<&str> = samples.iter().map(|s| s.0).collect();
            let round: Vec<&str> = ROWS.iter().map(|r| r.0).collect();
            assert_eq!(rows, [round.clone(), round].concat());
            assert!(
                samples.iter().all(|&(row, took)| if row == COMPUTE_COLD {
                    took == 0.0015
                } else {
                    took >= PAUSE.as_secs_f64()
                }),
                "{samples:?}"
            );

            assert_eq!(log[0]["params"]["textDocument"]["languageId"], id);
            let methods: Vec<&str> = log[1..]
                .iter()
                .filter_map(|m| m["method"].as_str())
                .map(|m| m.trim_start_matches("textDocument/"))
                .collect();
            let edit = ["didChange", "diagnostic"];
            let one = [
                &edit[..],
                &["semanticTokens/full", "semanticTokens/full"],
                &edit,
                &["semanticTokens/full/delta", "semanticTokens/full/delta"],
                &edit,
                &["semanticTokens/range", "semanticTokens/range"],
            ]
            .concat();
            assert_eq!(methods, [one.clone(), one, vec!["didClose"]].concat());

            let typed: Vec<&str> = log
                .iter()
                .filter_map(|m| m["params"]["contentChanges"][0]["text"].as_str())
                .collect();
            assert_eq!(typed, [" ", "", " ", "", " ", ""]);

            // The server numbers its answers, one per request.
            let mut answered = 0;
            let mut last_tokens = String::new();
            for message in log.iter().filter(|m| !m["id"].is_null()) {
                answered += 1;
                if let Some(previous) = message["params"]["previousResultId"].as_str() {
                    assert_eq!(previous, last_tokens);
                }
                if message["method"]
                    .as_str()
                    .is_some_and(|m| m.contains("semanticTokens/full"))
                {
                    last_tokens = answered.to_string();
                }
            }
        }
    }

    /// Diagnostics that a newer revision cancelled are pulled again before the
    /// first request is timed.
    #[test]
    fn a_cancelled_pull_is_sent_again() {
        for language in ["java", "kt"] {
            let (samples, log) = run(language, Fault::Cancelled, 1);
            assert_eq!(samples.unwrap().len(), ROWS.len());
            let methods: Vec<&str> = log[1..5]
                .iter()
                .filter_map(|message| message["method"].as_str())
                .collect();
            assert_eq!(
                methods,
                [
                    "textDocument/didChange",
                    "textDocument/diagnostic",
                    "textDocument/diagnostic",
                    "textDocument/semanticTokens/full"
                ]
            );
        }
    }

    /// An error or a malformed answer fails the session: it is no sample.
    #[test]
    fn a_bad_answer_fails_the_sampling() {
        const FULL: &str = "textDocument/semanticTokens/full";
        const DELTA: &str = "textDocument/semanticTokens/full/delta";
        const RANGE: &str = "textDocument/semanticTokens/range";
        for fault in [
            Fault::Unlogged,
            Fault::Error("textDocument/diagnostic"),
            Fault::Error(FULL),
            Fault::Error(DELTA),
            Fault::Error(RANGE),
            Fault::Answer(FULL, r#"{"resultId": "1", "data": []}"#),
            Fault::Answer(FULL, r#"{"data": [0, 0, 1, 0, 0]}"#),
            Fault::Answer(DELTA, r#"{"resultId": "1"}"#),
            Fault::Answer(DELTA, r#"{"resultId": 1, "edits": []}"#),
            Fault::Answer(RANGE, "null"),
        ] {
            assert!(run("java", fault, 1).0.is_err());
        }
    }

    #[test]
    fn computation_parses_durations_above_u32_max_microseconds() {
        use vlie_bench_harness_tests::lsp::{connected, frame};

        let (mut client, mut server) = connected();
        let note = json!({
            "jsonrpc": "2.0",
            "method": "$/logTrace",
            "params": {"message": "DEBUG semantic tokens 7 computed in 5000000000 us"}
        });
        server.write_all(&frame(&note)).unwrap();
        let seconds = computation(&mut client, "file:///A.java", "7").unwrap();
        assert_eq!(seconds, 5000.0);
    }
}

mod report {
    use vlie_bench_harness::record::Unit;
    use vlie_bench_harness::record::{Figure, ProjectRecord};
    use vlie_bench_interactive::lsp::{
        report::{errors_figure, judged, method_rows, token_rows},
        tokens,
    };

    /// Hover's p95 between the warm target and the hard limit meets one and
    /// misses the other; a method with no hard limit keeps one verdict.
    #[test]
    fn a_hover_row_gives_a_verdict_against_each_limit() {
        let row = |p95: f64| {
            let figures = ["textDocument/hover", "textDocument/definition"]
                .iter()
                .flat_map(|method| {
                    [("p50", 0.010), ("p95", p95)].map(|(label, value)| {
                        Figure::new(format!("{label} {method}"), Unit::Seconds, vec![value])
                    })
                })
                .collect();
            method_rows(&ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "probe (java)".to_string(),
                figures,
            })
        };

        let between = row(0.070);
        assert!(
            between[0].ends_with("  OVER 50ms, within 100ms"),
            "{between:?}"
        );
        assert!(between[1].ends_with("  OVER"), "{between:?}");
        let fast = row(0.040);
        assert!(fast[0].ends_with("  within 50ms, within 100ms"), "{fast:?}");
        assert!(fast[1].ends_with('%'), "{fast:?}");
        let slow = row(0.120);
        assert!(slow[0].ends_with("  OVER 50ms, OVER 100ms"), "{slow:?}");
        let at_target = row(0.050);
        assert!(
            at_target[0].ends_with("  OVER 50ms, within 100ms"),
            "{at_target:?}"
        );
        assert!(at_target[1].ends_with('%'), "{at_target:?}");
        let at_limit = row(0.100);
        assert!(
            at_limit[0].ends_with("  OVER 50ms, within 100ms"),
            "{at_limit:?}"
        );
    }

    /// A cold full request gets a verdict against REQ-1380, its computation
    /// one against REQ-8385, and a row with no budget none.
    #[test]
    fn a_budgeted_token_row_gives_a_verdict() {
        let figures = [tokens::FULL_COLD, tokens::COMPUTE_COLD, tokens::FULL_WARM]
            .iter()
            .flat_map(|row| {
                [("p50", 0.004), ("p95", 0.025)].map(|(label, value)| {
                    Figure::new(format!("{label} {row}"), Unit::Seconds, vec![value])
                })
            })
            .collect();
        let rows = token_rows(&ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "probe (kt)".to_string(),
            figures,
        });
        assert_eq!(rows.len(), 3);
        assert!(rows[0].ends_with("  within 30ms"), "{rows:?}");
        assert!(rows[1].ends_with("  OVER 20ms"), "{rows:?}");
        assert!(rows[2].ends_with("%  "), "{rows:?}");
    }

    /// A latency budget includes its bound; the computation's doesn't.
    #[test]
    fn a_token_budget_is_judged_at_its_boundary() {
        let budget = |row: &str| {
            tokens::ROWS
                .iter()
                .find(|(name, _)| *name == row)
                .and_then(|&(_, budget)| budget)
                .unwrap()
        };
        let full = |p95| judged(p95, budget(tokens::FULL_COLD));
        assert_eq!(full(0.030), "within 30ms");
        assert_eq!(full(0.0301), "OVER 30ms");
        let computation = |p95| judged(p95, budget(tokens::COMPUTE_COLD));
        assert_eq!(computation(0.0199), "within 20ms");
        assert_eq!(computation(0.020), "OVER 20ms");
    }

    /// A hover that only ever failed gets a row that says so and no verdict.
    #[test]
    fn a_hover_that_only_failed_has_no_verdict() {
        let rows = method_rows(&ProjectRecord {
            language: None,
            invalid_reason: None,
            name: "probe (kt)".to_string(),
            figures: vec![Figure::new(
                errors_figure("textDocument/hover"),
                Unit::Count,
                vec![2.0, 3.0],
            )],
        });
        assert_eq!(rows.len(), 1);
        assert!(
            rows[0].ends_with("no answer to time  5 error replies, not timed"),
            "{rows:?}"
        );
    }
}

mod gate {
    use std::path::Path;

    use serde_json::json;
    use std::time::{Duration, Instant};
    use vlie_bench_harness::facts::schema::Pos;
    use vlie_bench_harness::lsp_client::Response;
    use vlie_bench_harness::record::{Conditions, ProjectRecord};
    use vlie_bench_harness::record::{Figure, Record, Unit};
    use vlie_bench_harness::soak::{EDITS, WINDOW};
    use vlie_bench_interactive::lsp::sources::source_files;
    use vlie_bench_interactive::lsp::{
        file_uri,
        gate::{
            GROWTH, SoakTarget, collect_completions, completion_site, evaluate, growth,
            growth_figure, memory_figure, soak_edits,
        },
        report, sample,
        sources::Gaps,
        tokens,
    };

    fn record(last: f64) -> Record {
        let mut figures = vec![
            Figure::new("cold start: syntax answer", Unit::Seconds, vec![0.1]),
            Figure::new(
                "keystroke: p95 reparse and syntax answer",
                Unit::Seconds,
                vec![0.001],
            ),
        ];
        for &(method, class, _) in sample::METHODS {
            if class.budget().is_some() {
                figures.push(Figure::new(
                    format!("p95 {method}"),
                    Unit::Seconds,
                    vec![0.001],
                ));
            }
        }
        for &(name, budget) in tokens::ROWS {
            if budget.is_some() {
                figures.push(Figure::new(
                    format!("p95 {name}"),
                    Unit::Seconds,
                    vec![0.001],
                ));
            }
        }
        for window in 1..=EDITS / WINDOW {
            figures.push(Figure::new(
                format!("soak completion p95 window {window}"),
                Unit::Seconds,
                vec![0.001],
            ));
            figures.push(Figure::new(
                memory_figure(window),
                Unit::Bytes,
                vec![if window == EDITS / WINDOW {
                    last
                } else {
                    1000.0
                }],
            ));
        }
        figures.extend(growth(&figures));
        Record {
            kind: "lsp-gate".into(),
            label: "test".into(),
            gated: true,
            conditions: Conditions::current("release", None, false),
            projects: vec![ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "test (java)".into(),
                figures,
            }],
        }
    }

    /// Takes the growth from the windows again, after a test changed them.
    fn regrow(record: &mut Record) {
        let figures = &mut record.projects[0].figures;
        figures.retain(|figure| figure.name != GROWTH);
        figures.extend(growth(figures));
    }

    #[test]
    fn checks_only_keeps_correctness_and_memory_independent_of_latency() {
        use vlie_bench_interactive::lsp::gate::evaluate_mode;
        let mut measured = record(1000.0);
        for figure in &mut measured.projects[0].figures {
            if figure.unit == Unit::Seconds {
                figure.samples = vec![1000.0];
            }
        }
        assert!(!evaluate(&measured, &[], &[]).0);
        assert!(evaluate_mode(&measured, &[], &[], true).0);
        let mut missing = measured.clone();
        missing.projects[0]
            .figures
            .retain(|f| f.name != "cold start: syntax answer");
        assert!(!evaluate_mode(&missing, &[], &[], true).0);
        assert!(!evaluate_mode(&measured, &["wrong answer".into()], &[], true).0);
        assert!(!evaluate_mode(&record(1200.0), &[], &[], true).0);
        measured.retain_checks();
        assert!(
            measured.projects[0]
                .figures
                .iter()
                .all(|f| f.unit != Unit::Seconds)
        );
        assert!(measured.projects[0].figure(GROWTH).is_some());
    }

    #[test]
    fn nightly_gate_rejects_twenty_percent_growth() {
        assert!(evaluate(&record(1100.0), &[], &[]).0);
        assert!(!evaluate(&record(1200.0), &[], &[]).0);
    }

    /// The gate reads the growth that the record has, and the session with the
    /// largest one decides.
    #[test]
    fn nightly_gate_judges_the_recorded_growth_of_every_session() {
        let growth_of = |samples: Vec<f64>| {
            let mut measured = record(1000.0);
            let figures = &mut measured.projects[0].figures;
            figures.retain(|figure| figure.name != GROWTH);
            figures.push(growth_figure(samples));
            evaluate(&measured, &[], &[])
        };
        assert!(growth_of(vec![2.0, 10.0]).0);
        let (passed, summary) = growth_of(vec![2.0, 12.0, 3.0]);
        assert!(!passed);
        assert!(
            summary.contains("| soak RSS growth (%) | 12.00 | 10.00 | FAIL |"),
            "{summary}"
        );
        let (passed, summary) = growth_of(Vec::new());
        assert!(!passed);
        assert!(
            summary.contains("| soak RSS growth (%) | missing |"),
            "{summary}"
        );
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
        let (passed, summary) = evaluate(&measured, &[], &ineligible);
        assert!(passed);
        for (name, _) in tokens::ROWS {
            assert!(!summary.contains(name));
        }
        let (passed, summary) = evaluate(&measured, &[], &[]);
        assert!(!passed);
        for (name, budget) in tokens::ROWS {
            if budget.is_some() {
                assert!(summary.contains(&format!("| {name} | missing |")));
            }
        }
    }

    /// Without token rows, a project passes only when its selection read
    /// every source and none has the size. A selection that failed is a
    /// failure and exempts nothing.
    #[test]
    fn nightly_gate_fails_on_a_failed_source_selection() {
        let mut measured = record(1000.0);
        let project = &mut measured.projects[0];
        project.figures.retain(|figure| {
            !tokens::ROWS
                .iter()
                .any(|(name, _)| figure.name == format!("p95 {name}"))
        });
        let project = project.name.clone();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("Short.java"), "class Short {}\n").unwrap();
        let missing = tmp.path().join("missing");
        let select = |dir: &Path, gate: bool| {
            let mut gaps = Gaps::default();
            let file = gaps
                .selected(&project, gate, source_files(dir, "java"))
                .map(|found| {
                    let sources = found?;
                    gaps.tokens_file(&project, &sources).map(Path::to_path_buf)
                });
            (file, gaps)
        };

        let (file, gaps) = select(tmp.path(), true);
        assert_eq!(file.unwrap(), None);
        assert_eq!(gaps.without_tokens, std::slice::from_ref(&project));
        assert!(evaluate(&measured, &gaps.failures, &gaps.without_tokens).0);

        let (file, gaps) = select(&missing, true);
        assert_eq!(file.unwrap(), None);
        assert!(gaps.without_tokens.is_empty());
        assert_eq!(gaps.failures.len(), 1, "{:?}", gaps.failures);
        assert!(gaps.failures[0].starts_with(&project));
        let (passed, summary) = evaluate(&measured, &gaps.failures, &gaps.without_tokens);
        assert!(!passed);
        assert!(summary.contains(&format!("| {} | missing |", tokens::DELTA_WARM)));

        // A run nothing gates has no use for a partial record.
        assert!(select(&missing, false).0.is_err());
    }

    #[test]
    fn nightly_gate_rejects_missing_and_slow_samples() {
        let mut measured = record(1000.0);
        let name = format!("p95 {}", tokens::DELTA_WARM);
        measured.projects[0]
            .figures
            .iter_mut()
            .find(|f| f.name == name)
            .unwrap()
            .samples = vec![0.006];
        assert!(!evaluate(&measured, &[], &[]).0);
        measured = record(1000.0);
        let name = format!("p95 {}", tokens::COMPUTE_COLD);
        let figure = measured.projects[0]
            .figures
            .iter_mut()
            .find(|f| f.name == name)
            .unwrap();
        figure.samples = vec![0.019_999];
        assert!(evaluate(&measured, &[], &[]).0);
        measured.projects[0]
            .figures
            .iter_mut()
            .find(|f| f.name == name)
            .unwrap()
            .samples = vec![0.020];
        assert!(!evaluate(&measured, &[], &[]).0);
        measured.projects[0].figures.retain(|f| f.name != name);
        assert!(!evaluate(&measured, &[], &[]).0);
        measured = record(1000.0);
        let name = "p95 textDocument/references (private)";
        let figures = &mut measured.projects[0].figures;
        figures.iter_mut().find(|f| f.name == name).unwrap().samples = vec![0.020];
        assert!(!evaluate(&measured, &[], &[]).0);
        measured.projects[0].figures.retain(|f| f.name != name);
        assert!(!evaluate(&measured, &[], &[]).0);
    }

    #[test]
    fn documented_rename_refusals_pass_but_real_errors_fail() {
        use super::sample::test_server;
        let uri = "file:///Box.java";
        for (error, passes) in [
            (
                json!({"code": -32803,
                    "message":"can't rename a library declaration or its override"}),
                true,
            ),
            (
                json!({"code": -32803,"message":"can't rename before the workspace is analyzed"}),
                false,
            ),
            (json!({"code": -32603,"message":"internal error"}), false),
        ] {
            let mut first = true;
            let measured = sample::sample(
                &mut test_server(move |request| {
                    if request["method"] == "textDocument/prepareRename" && first {
                        first = false;
                        Err(error.clone())
                    } else {
                        Ok(serde_json::Value::Null)
                    }
                }),
                uri,
                "class Box { String name; }",
                20,
                &[],
                Some(uri),
            )
            .unwrap();
            let mut input = record(1000.0);
            let method = "textDocument/prepareRename";
            assert_eq!(measured.samples[method].len(), if passes { 3 } else { 2 });
            input.projects[0].figures.push(Figure::new(
                report::errors_figure(method),
                Unit::Count,
                vec![measured.errors.get(method).copied().unwrap_or(0) as f64],
            ));
            assert_eq!(evaluate(&input, &[], &[]).0, passes);
        }
    }

    #[test]
    fn java_sites_ignore_long_headers() {
        use super::sample::test_server;
        let dir = tempfile::tempdir().unwrap();
        let java = dir.path().join("A.java");
        let header = format!(
            "/* https://example.org/license */\npackage demo;\nimport {};\n",
            (0..30)
                .map(|i| format!("segment{i}"))
                .collect::<Vec<_>>()
                .join(".")
        );
        let jv =
            format!("{header}class A {{ void test(String value) {{\n    value.length();\n}} }}\n");
        std::fs::write(&java, &jv).unwrap();
        let facts = [
            json!({"k":"block","file":"A.java","kind":"method","range":[3,34,5,1],"head":[3,10]}),
            json!({"k":"select","file":"A.java","pos":[4,10],"kind":"member",
                "receiver":"java.lang.String","receiver_kind":"param","name":"length",
                "name_range":[4,10,4,16],"members":["length"]}),
            json!({"k":"summary","project":"test","jdk":"25","files":1,"errors":0,
                "unresolved":0,"max_unresolved":0}),
        ]
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
        let java_sites = vlie_bench_harness::facts::Facts::parse(dir.path(), &facts)
            .unwrap()
            .soak_member_sites(20);
        let mut client = test_server(|request| {
            assert_eq!(
                request["params"]["position"],
                json!({"line":4,"character":10})
            );
            Ok(json!([{"label":"length"}]))
        });
        let target = completion_site(&mut client, &file_uri(&java), &java_sites).unwrap();
        assert_eq!(target.position, Pos(4, 10));
        assert_eq!(target.label, "length");
    }

    #[test]
    fn failed_soak_completion_reports_the_cause() {
        let now = Instant::now();
        for (result, expected) in [
            (
                Err(json!({"code": -32801, "message": "project changed"})),
                "project changed",
            ),
            (Ok(json!([])), "expected label missing"),
        ] {
            let response = Response {
                result,
                sent: now,
                first: now,
                last: now,
            };
            let mut samples = vec![Vec::new()];
            let error = collect_completions(&mut samples, vec![(0, Ok(response))], "length")
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
            assert!(error.contains("window 1 for length"), "{error}");
            assert!(samples[0].is_empty());
        }
    }

    #[test]
    fn failed_soak_retains_finished_windows() {
        use super::sample::test_server;
        let mut client = test_server(|_| Ok(json!([{"label":"length"}])));
        let target = SoakTarget {
            uri: "file:///A.java".into(),
            position: Pos(0, 10),
            label: "length".into(),
        };
        client.open(&target.uri, "java", "value.length()").unwrap();
        let mut figures = Vec::new();
        let result = soak_edits(
            &mut client,
            &target,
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
        );
        assert!(result.is_err());
        assert!(figures.iter().any(|f| f.name == memory_figure(1)));
        assert!(
            figures
                .iter()
                .any(|f| f.name == "soak completion p95 window 1")
        );
        assert!(!figures.iter().any(|f| f.name == memory_figure(2)));
    }

    #[test]
    fn formatting_hover_and_missing_windows_fail_the_gate() {
        for (name, value) in [
            ("p95 textDocument/formatting", 0.100),
            ("p95 textDocument/hover", 0.101),
        ] {
            let mut measured = record(1000.0);
            measured.projects[0]
                .figures
                .iter_mut()
                .find(|f| f.name == name)
                .unwrap()
                .samples = vec![value];
            assert!(!evaluate(&measured, &[], &[]).0);
        }
        let mut measured = record(1000.0);
        measured.projects[0]
            .figures
            .retain(|f| f.name != memory_figure(5));
        regrow(&mut measured);
        assert!(!evaluate(&measured, &[], &[]).0);
    }

    #[test]
    fn full_soak_gates_a_twenty_percent_rss_increase() {
        use super::sample::test_server;
        let mut client = test_server(|_| Ok(json!([{"label":"length"}])));
        let target = SoakTarget {
            uri: "file:///A.java".into(),
            position: Pos(0, 10),
            label: "length".into(),
        };
        client.open(&target.uri, "java", "value.length()").unwrap();
        let mut figures = Vec::new();
        soak_edits(
            &mut client,
            &target,
            Duration::ZERO,
            EDITS,
            |window| Ok(if window == EDITS / WINDOW { 1200 } else { 1000 }),
            &mut figures,
        )
        .unwrap();
        assert_eq!(figures.len(), 2 * EDITS / WINDOW);
        let mut measured = record(1000.0);
        for figure in figures
            .into_iter()
            .filter(|figure| figure.unit == Unit::Bytes)
        {
            let stored = measured.projects[0]
                .figures
                .iter_mut()
                .find(|f| f.name == figure.name)
                .unwrap();
            *stored = figure;
        }
        regrow(&mut measured);
        assert!(!evaluate(&measured, &[], &[]).0);
    }
}
