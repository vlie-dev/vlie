// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public server-comparison scenario and session contracts.

use vlie_test_support as _;

mod driver {
    use vlie_bench_harness::{outcome::Outcome, servers::LaunchContext};
    use vlie_bench_harness_tests::minimal_description;
    use vlie_bench_servers::servers::record::ScenarioResult;
    use vlie_bench_servers::servers::{
        build_phase_seconds, choose, clear_state, merge, once, scratch_clone, start_from_no_model,
    };

    /// A run without a server it was asked for would pass for one that
    /// measured it.
    #[test]
    fn an_unknown_server_is_refused_beside_a_known_one() {
        let all = [minimal_description()];
        let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|i| (*i).to_string()).collect() };
        assert_eq!(choose(&all, &[]).unwrap().len(), 1);
        assert_eq!(choose(&all, &ids(&["example"])).unwrap().len(), 1);
        let error = choose(&all, &ids(&["example", "jdlts"])).unwrap_err();
        assert!(error.to_string().contains("jdlts"), "{error}");
    }

    /// REQ-3935: a cold run starts from no state, so state that is still
    /// there after the attempt to delete it is an error.
    #[test]
    fn state_is_deleted_or_the_run_is_not_cold() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = LaunchContext {
            install: dir.path().to_path_buf(),
            jdk: None,
            heap: String::new(),
            collector: String::new(),
            state: dir.path().join("state"),
            project: dir.path().join("project"),
            port: None,
        };
        let mut desc = minimal_description();
        desc.state.paths = vec!["{state}".to_string(), "{project}/.example".to_string()];
        // Neither is there yet.
        clear_state(&desc, &ctx).unwrap();
        std::fs::create_dir_all(ctx.state.join("index")).unwrap();
        std::fs::create_dir(&ctx.project).unwrap();
        std::fs::write(ctx.project.join(".example"), "").unwrap();
        clear_state(&desc, &ctx).unwrap();
        assert!(!ctx.state.exists());
        assert!(!ctx.project.join(".example").exists());
        // A path that can't be looked at isn't known to be gone.
        std::fs::remove_dir(&ctx.project).unwrap();
        std::fs::write(&ctx.project, "").unwrap();
        let error = clear_state(&desc, &ctx).unwrap_err().to_string();
        assert!(error.contains(".example"), "{error}");
    }

    #[test]
    fn merging_keeps_each_runs_samples_apart() {
        let mut into = Vec::new();
        let first = once("B2", "first syntax answer", "cold").passed(1.0);
        merge(&mut into, vec![first], 0);
        let second = once("B2", "first syntax answer", "cold").passed(2.0);
        merge(&mut into, vec![second], 1);
        assert_eq!(into.len(), 1);
        assert_eq!(into[0].runs, vec![vec![1.0], vec![2.0]]);
        assert_eq!(into[0].outcomes.count(Outcome::Passed), 2);
    }

    fn cold_milestones() -> Vec<ScenarioResult> {
        let mut results = Vec::new();
        for (run, seconds) in [(0, 9.0), (1, 10.0)] {
            let semantic = once("B3", "first semantic answer", "cold").passed(seconds);
            let warm = once("B3", "first semantic answer", "warm").passed(1.0);
            merge(&mut results, vec![semantic, warm], run);
        }
        results
    }

    /// A server that reads a prepared model starts its clock at the
    /// preparation, so A7 is added to each cold milestone and no warm one.
    #[test]
    fn a_model_servers_cold_milestones_include_its_preparation() {
        let mut results = cold_milestones();
        results.push(once("A7", "model preparation", "cold").passed(20.0));
        start_from_no_model(&mut results, true);
        let totals: Vec<&ScenarioResult> = results.iter().filter(|r| r.id == "A8").collect();
        assert_eq!(totals.len(), 1);
        assert_eq!(
            totals[0].figure,
            "first semantic answer, from no model (cold)"
        );
        assert_eq!(totals[0].runs, vec![vec![29.0], vec![30.0]]);
        assert_eq!(totals[0].start, "import start");
        assert_eq!(totals[0].outcomes.count(Outcome::Passed), 2);
    }

    /// A server that imports inside its startup already has the import in
    /// its milestones, so they are repeated as they are.
    #[test]
    fn a_self_importing_servers_milestones_are_repeated_unchanged() {
        let mut results = cold_milestones();
        start_from_no_model(&mut results, false);
        let totals: Vec<&ScenarioResult> = results.iter().filter(|r| r.id == "A8").collect();
        assert_eq!(totals.len(), 1);
        assert_eq!(totals[0].runs, vec![vec![9.0], vec![10.0]]);
        assert_eq!(totals[0].start, "process spawn");
    }

    #[test]
    fn a_failed_preparation_leaves_no_total() {
        let mut results = cold_milestones();
        results.push(once("A7", "model preparation", "cold").failed(Outcome::Error));
        start_from_no_model(&mut results, true);
        assert!(results.iter().all(|r| r.id != "A8"));
    }

    #[test]
    fn the_build_phase_seconds_are_read_from_the_sync_line() {
        assert_eq!(
            build_phase_seconds(
                "Syncing project at /p...\nMaven build phase: ran test-compile, 8.7 s\n"
            ),
            Some(8.7)
        );
        assert_eq!(
            build_phase_seconds("Maven build phase: skipped, built since the last change"),
            Some(0.0)
        );
        assert_eq!(build_phase_seconds("Syncing project at /p...\n"), None);
    }

    #[test]
    fn a_scratch_clone_replaces_the_previous_one() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("A.java"), "class A {}").unwrap();
        let to = dir.path().join("work/to");
        scratch_clone(&from, &to).unwrap();
        std::fs::write(to.join("edited.java"), "x").unwrap();
        scratch_clone(&from, &to).unwrap();
        assert!(to.join("A.java").is_file());
        assert!(!to.join("edited.java").exists());
    }
}

mod catalog {
    use std::collections::BTreeSet;

    use vlie_bench_servers::servers::catalog::{CATALOG, Spec};

    /// The identifiers SPC-0831's catalog table lists, read from the
    /// specification itself.
    fn specified() -> BTreeSet<String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../project/specs/SPC-0831-server-comparison.md"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let table = text
            .split("### Scenarios")
            .nth(1)
            .unwrap()
            .split("### Resources")
            .next()
            .unwrap();
        let mut ids = BTreeSet::new();
        for line in table
            .lines()
            .filter(|l| l.starts_with("| ") && !l.starts_with("| Group"))
        {
            for word in line.split(|c: char| !c.is_ascii_alphanumeric()) {
                let mut chars = word.chars();
                let is_id = chars.next().is_some_and(|c| ('A'..='Q').contains(&c))
                    && word.len() <= 3
                    && chars.clone().count() > 0
                    && chars.all(|c| c.is_ascii_digit());
                if is_id {
                    ids.insert(word.to_string());
                }
            }
        }
        ids
    }

    #[test]
    fn the_catalog_matches_the_specification() {
        let catalog: BTreeSet<String> = CATALOG.iter().map(|s| s.id.to_string()).collect();
        let specified = specified();
        let missing: Vec<_> = specified.difference(&catalog).collect();
        let extra: Vec<_> = catalog.difference(&specified).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "in SPC-0831 only: {missing:?}; in the catalog only: {extra:?}"
        );
        assert_eq!(CATALOG.len(), catalog.len(), "an identifier repeats");
    }

    #[test]
    fn the_catalog_has_every_group_a_to_q_in_order() {
        let groups: Vec<char> = CATALOG.iter().map(Spec::group).collect();
        let mut sorted = groups.clone();
        sorted.sort();
        assert_eq!(groups, sorted);
        let distinct: BTreeSet<char> = groups.into_iter().collect();
        assert_eq!(distinct, ('A'..='Q').collect());
    }
}

mod record {
    use serde_json::Value;
    use vlie_bench_harness::outcome::Outcome;
    use vlie_bench_harness::{
        outcome::Tally,
        record::{Conditions, Unit},
    };
    use vlie_bench_servers::servers::record::{
        ComparisonConditions, ComparisonRecord, Kind, ProjectResult, ScenarioResult,
        ServerConditions, ServerResult, project_lines, summary,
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

    #[test]
    fn a_per_run_figure_reports_its_minimum_and_spread() {
        let line = summary(&scenario(Kind::PerRun, vec![vec![2.0], vec![2.2]]));
        assert_eq!(line, "2.00 s (spread 10%), first round 200.0 ms");
    }

    #[test]
    fn a_saved_record_reads_back_unchanged() {
        let record = sample_record();
        let root = std::env::temp_dir().join(format!("vlie-servers-{}", std::process::id()));
        let path = record.save(&root).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(path.ends_with(format!("{}-servers-t.json", record.conditions.revision)));
        assert_eq!(
            serde_json::from_str::<ComparisonRecord>(&text).unwrap(),
            record
        );
    }

    #[test]
    fn the_report_names_both_events_and_flags_an_unimported_build() {
        let report = sample_record().report();
        assert!(
            report
                .contains("E1 completion after a dot (request first byte -> response first byte)")
        );
        assert!(report.contains("[build not imported]"));
        assert!(report.contains("not measured: jdtls: no installation"));
        assert!(report.contains("(imports: self; keeps nothing between sessions)"));
        assert!(report.contains("passed 1/2, timeout 1"));
    }

    /// `E10` sorts before `E2` as text, and the catalog lists it after.
    #[test]
    fn the_report_lists_scenarios_in_catalog_order() {
        let row = |id: &str, figure: &str| ScenarioResult {
            id: id.to_string(),
            figure: figure.to_string(),
            ..scenario(Kind::PerRun, vec![vec![1.0]])
        };
        let project = ProjectResult {
            project: "guava".to_string(),
            servers: vec![ServerResult {
                server: "vlie".to_string(),
                imported: true,
                scenarios: vec![
                    row("E10", "b"),
                    row("E2", "z"),
                    row("E2", "a"),
                    row("A1", "c"),
                ],
            }],
        };
        let lines = project_lines(&project);
        let titles: Vec<&str> = lines
            .iter()
            .filter(|l| !l.starts_with(' '))
            .filter_map(|l| l.split(" (").next())
            .collect();
        assert_eq!(titles, ["A1 c", "E2 a", "E2 z", "E10 b"]);
    }

    fn sample_record() -> ComparisonRecord {
        ComparisonRecord {
            label: "t".to_string(),
            conditions: Conditions::current("dist", None, true),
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
                id: "java-language-server".to_string(),
                name: "java-language-server".to_string(),
                version: "1".to_string(),
                settings: Value::Null,
                import: "self".to_string(),
                persisted_state: "keeps nothing between sessions".to_string(),
            }],
            skipped: vec!["jdtls: no installation".to_string()],
            projects: vec![ProjectResult {
                project: "guava".to_string(),
                servers: vec![ServerResult {
                    server: "java-language-server".to_string(),
                    imported: false,
                    scenarios: vec![scenario(Kind::PerRequest, vec![vec![0.01]])],
                }],
            }],
        }
    }
}

mod milestones {
    use super::session::{Fixture, Outcomes};
    use serde_json::json;
    use std::time::Duration;
    use vlie_bench_harness::{
        facts::positions::{Expected, Site},
        outcome::Outcome,
    };
    use vlie_bench_servers::servers::milestones::{PLANTED_LINE, passing, plant, poll_within, run};

    /// REQ-4012: a project with no call and no type to ask for has no site,
    /// which isn't a request the server doesn't offer nor one answered at
    /// spawn.
    #[test]
    fn a_milestone_without_a_probe_has_no_site() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let first = Site {
            file: fixture.dir.path().join("A.java"),
            position: vlie_bench_harness::facts::schema::Pos(0, 0),
            expected: Expected::Symbols(vec!["A".to_string()]),
        };
        let planted = plant(&first.file).unwrap();
        let offered = json!({"diagnosticProvider": {}});
        let mut session = fixture.session(offered, |request| {
            let error = json!({"severity": 1, "range": {
                "start": {"line": PLANTED_LINE, "character": 0},
                "end": {"line": PLANTED_LINE, "character": 1}}});
            Some(Ok(match request["method"].as_str() {
                Some("textDocument/documentSymbol") => json!([{"name": "A"}]),
                _ => json!({"items": [error]}),
            }))
        });
        run(&mut session, &first, &planted);
        assert_eq!(session.outcomes("B2"), [Outcome::Passed]);
        assert_eq!(session.outcomes("B4"), [Outcome::Passed]);
        for id in ["B3", "B5", "B6"] {
            assert_eq!(session.outcomes(id), [Outcome::NoSite], "{id}");
        }
    }

    /// A server that can't be read any more never reaches a milestone, so the
    /// wait for one ends at once and not at its limit.
    #[test]
    fn a_wait_for_a_milestone_ends_when_the_server_breaks_the_framing() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.broken_session();
        let reached = poll_within(&mut session, Duration::from_secs(2), |s| {
            passing(s.request("textDocument/documentSymbol", json!({})), |_| {
                true
            })
        });
        assert_eq!(reached, Err(Outcome::Error));
    }

    /// A probe may take longer than what is left of the milestone's time, and
    /// an answer after that time didn't reach it.
    #[test]
    fn a_probe_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.session(json!({}), |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!([])))
        });
        let reached = poll_within(&mut session, Duration::from_millis(50), |s| {
            passing(s.request("textDocument/documentSymbol", json!({})), |_| {
                true
            })
        });
        assert_eq!(reached, Err(Outcome::Timeout));
    }

    #[test]
    fn the_planted_file_takes_the_first_files_package_and_errs_on_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("A.java");
        std::fs::write(&first, "// header\npackage a.b;\nclass A {}\n").unwrap();
        let planted = plant(&first).unwrap();
        let text = std::fs::read_to_string(planted).unwrap();
        assert!(text.starts_with("package a.b;\n"));
        assert_eq!(
            text.lines().nth(PLANTED_LINE as usize),
            Some("    int value = \"text\";")
        );
    }
}

mod session {
    /// A `client/registerCapability` request registering `method` with
    /// `options`, as a server sends one.
    pub(crate) fn registration(method: &str, options: Value) -> Message {
        let now = Instant::now();
        let mut value = json!({
            "method": "client/registerCapability",
            "params": {"registrations": [{"id": "1", "method": method}]},
        });
        value["params"]["registrations"][0]["registerOptions"] = options;
        Message {
            value,
            first: now,
            last: now,
        }
    }

    use std::io::{BufReader, Write as _};

    use serde_json::{Value, json};
    use std::time::Instant;
    use vlie_bench_harness::{
        facts::Facts,
        judge::failure,
        lsp_client::{Client, Message},
        outcome::Outcome,
        record::Unit,
        servers::Description,
    };
    use vlie_bench_harness_tests::{
        lsp::{connected, frame, read_frame},
        minimal_description,
    };
    use vlie_bench_servers::servers::session::{
        Progress, Session, client_capabilities, provider_options,
    };

    /// The project a session of a fake server works on: its files, the facts
    /// about them and a description that waits for no notification.
    pub(crate) struct Fixture {
        pub dir: tempfile::TempDir,
        pub desc: Description,
        pub facts: Facts,
    }

    impl Fixture {
        /// A project of `files`, each a name and its text, with the facts
        /// lines `facts` beside a line for each file.
        pub(crate) fn new(files: &[(&str, &str)], facts: &[Value]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut lines = Vec::new();
            for (name, text) in files {
                std::fs::write(dir.path().join(name), text).unwrap();
                let file = json!({"k": "file", "file": name, "module": ":app",
                    "compilation": "main", "lines": text.lines().count(), "chars": text.len()});
                lines.push(file.to_string());
            }
            lines.extend(facts.iter().map(Value::to_string));
            let summary = json!({"k": "summary", "project": "p", "jdk": "25",
                "files": files.len(), "errors": 0, "unresolved": 0, "max_unresolved": 0});
            lines.push(summary.to_string());
            let facts = Facts::parse(dir.path(), &lines.join("\n")).unwrap();
            let mut desc = minimal_description();
            desc.readiness.clear();
            Self { dir, desc, facts }
        }

        /// A session with a server that advertises `capabilities` and gives
        /// each request the result or the error `answer` returns for it,
        /// until it returns `None` and the server exits.
        pub(crate) fn session(
            &self,
            capabilities: Value,
            mut answer: impl FnMut(&Value) -> Option<Result<Value, Value>> + Send + 'static,
        ) -> Session<'_> {
            let (client, mut server) = connected();
            let mut input = BufReader::new(server.try_clone().unwrap());
            std::thread::spawn(move || {
                while let Some(message) = read_frame(&mut input) {
                    if message.get("id").is_none() {
                        continue;
                    }
                    let mut reply = json!({"jsonrpc": "2.0", "id": message["id"]});
                    match answer(&message) {
                        Some(Ok(result)) => reply["result"] = result,
                        Some(Err(error)) => reply["error"] = error,
                        None => break,
                    }
                    if server.write_all(&frame(&reply)).is_err() {
                        break;
                    }
                }
                let _ = server.shutdown(std::net::Shutdown::Both);
            });
            let project = self.dir.path().to_path_buf();
            let mut session = Session::over(client, &self.desc, &self.facts, project, "cold");
            session.capabilities = capabilities;
            session
        }

        /// A session with a server that answers its `n`th request with what
        /// `answer` returns for `n`, and leaves it unanswered on `None`.
        pub(crate) fn unanswered(
            &self,
            answer: impl Fn(usize) -> Option<Value> + Send + 'static,
        ) -> Session<'_> {
            let (client, mut server) = connected();
            let mut input = BufReader::new(server.try_clone().unwrap());
            std::thread::spawn(move || {
                let mut asked = 0;
                while let Some(message) = read_frame(&mut input) {
                    if message.get("id").is_none() {
                        continue;
                    }
                    asked += 1;
                    if let Some(result) = answer(asked) {
                        let reply = json!({"id": message["id"], "result": result});
                        server.write_all(&frame(&reply)).unwrap();
                    }
                }
            });
            let project = self.dir.path().to_path_buf();
            Session::over(client, &self.desc, &self.facts, project, "cold")
        }

        /// A session with a server whose first bytes aren't LSP.
        pub(crate) fn broken_session(&self) -> Session<'_> {
            let (client, mut server) = connected();
            server.write_all(b"Content-Length: many\r\n\r\n").unwrap();
            std::thread::spawn(move || {
                let mut input = BufReader::new(server);
                while read_frame(&mut input).is_some() {}
            });
            let project = self.dir.path().to_path_buf();
            Session::over(client, &self.desc, &self.facts, project, "cold")
        }

        /// A session whose server has already exited.
        pub(crate) fn dead_session(&self, capabilities: Value) -> Session<'_> {
            let mut session = self.session(capabilities, |_| None);
            let error = session.request("ping", Value::Null).unwrap_err();
            assert_eq!(vlie_bench_harness::judge::failure(&error), Outcome::Crashed);
            session
        }
    }

    pub(super) trait Outcomes {
        fn outcomes(&self, id: &str) -> Vec<Outcome>;
    }

    impl Outcomes for Session<'_> {
        fn outcomes(&self, id: &str) -> Vec<Outcome> {
            let mut outcomes: Vec<Outcome> = self
                .results()
                .iter()
                .filter(|r| r.id == id)
                .flat_map(|r| r.outcomes.0.keys().copied())
                .collect();
            outcomes.sort();
            outcomes.dedup();
            outcomes
        }
    }

    /// A6: a server that crashed before the shutdown didn't answer it late.
    #[cfg(unix)]
    #[test]
    fn a_crashed_server_has_no_shutdown_time() {
        let fixture = Fixture::new(&[], &[]);
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "exit 3"]);
        let client = Client::spawn(command, None, Box::new(|_| Value::Null)).unwrap();
        let project = fixture.dir.path().to_path_buf();
        let mut session = Session::over(client, &fixture.desc, &fixture.facts, project, "cold");
        let ended = session.request("ping", Value::Null).unwrap_err();
        assert_eq!(vlie_bench_harness::judge::failure(&ended), Outcome::Crashed);
        let results = session.finish();
        let shutdown = results.iter().find(|r| r.id == "A6").unwrap();
        assert_eq!(shutdown.outcomes.count(Outcome::Crashed), 1, "{shutdown:?}");
        assert!(shutdown.runs.iter().all(Vec::is_empty));
    }

    /// REQ-3944, REQ-3967, REQ-3968: memory a server left unread is still a
    /// figure in bytes, which a later run's reading joins, and it says why
    /// there is none.
    #[test]
    fn a_memory_figure_without_a_reading_keeps_its_unit_and_its_reason() {
        let fixture = Fixture::new(&[], &[]);
        for (mut session, outcome) in [
            (fixture.dead_session(json!({})), Outcome::Crashed),
            (fixture.broken_session(), Outcome::Error),
        ] {
            let ended = session.request("ping", Value::Null).unwrap_err();
            assert_eq!(failure(&ended), outcome);
            session.close_all_and_settle();
            let results = session.finish();
            for id in ["N1", "N3"] {
                let result = results.iter().find(|r| r.id == id).unwrap();
                assert_eq!(result.unit, Unit::Bytes, "{id}");
                assert_eq!(result.outcomes.count(outcome), 1, "{id}: {result:?}");
            }
        }
    }

    /// REQ-3944: a server that still runs didn't crash, whatever the sampler
    /// missed.
    #[test]
    fn an_unread_memory_figure_of_a_running_server_failed() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.session(json!({}), |_| Some(Ok(Value::Null)));
        session.record_memory("N3", "resident memory", None);
        assert_eq!(session.outcomes("N3"), [Outcome::Failed]);
        assert_eq!(session.results()[0].unit, Unit::Bytes);
    }

    /// REQ-3985: a session's log under `<server>-<project>/logs/` names the
    /// progress file beside it, and each line carries the server, project,
    /// session and what happened, appended in order.
    #[test]
    fn a_session_appends_its_progress_beside_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("other-server-jackson-databind/logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log = logs.join("run0-cold.log");
        for line in [
            json!({"event": "start"}),
            json!({"event": "sample", "id": "B3"}),
        ] {
            Progress::open(&log, "other-server").unwrap().write(line);
        }
        let text = std::fs::read_to_string(logs.join("progress.jsonl")).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(lines[0]["event"], "start");
        assert_eq!(lines[1]["id"], "B3");
        for line in &lines {
            assert_eq!(line["server"], "other-server");
            assert_eq!(line["project"], "jackson-databind");
            assert_eq!(line["session"], "run0-cold");
            assert!(line["t"].as_u64().is_some_and(|t| t > 0), "{line}");
        }
    }

    /// REQ-3996: the session that measures discovery without notifications
    /// declares no watched-file registration, and every other capability as
    /// the main session does.
    #[test]
    fn a_session_without_watcher_registration_declares_none() {
        let with = client_capabilities(true).unwrap();
        let without = client_capabilities(false).unwrap();
        let declared =
            |c: &Value| c["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"].clone();
        assert_eq!(declared(&with), json!(true));
        assert_eq!(declared(&without), json!(false));
        let mut rest = without;
        rest["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"] = json!(true);
        assert_eq!(rest, with);
    }

    /// REQ-3990: a server that registers completion after `initialized`, and
    /// leaves it out of its `initialize` answer, offers resolve and its
    /// trigger characters through the registration's options.
    #[test]
    fn a_registered_provider_has_its_registration_options() {
        let capabilities = json!({"hoverProvider": true});
        let registered = [registration(
            "textDocument/completion",
            json!({"resolveProvider": true, "triggerCharacters": [".", "@"]}),
        )];
        let options = provider_options(&capabilities, &registered, "completionProvider");
        assert_eq!(options["resolveProvider"], json!(true), "{options}");
        assert_eq!(options["triggerCharacters"], json!([".", "@"]), "{options}");
        let hover = provider_options(&capabilities, &registered, "hoverProvider");
        assert_eq!(hover, json!({}));
        assert!(provider_options(&capabilities, &registered, "signatureHelpProvider").is_null());
    }

    /// Options the `initialize` answer gives are kept, and a later
    /// registration's options are laid over them.
    #[test]
    fn a_registration_adds_to_the_initialize_options() {
        let capabilities = json!({"completionProvider": {"triggerCharacters": ["."]}});
        let registered = [registration(
            "textDocument/completion",
            json!({"resolveProvider": true}),
        )];
        let options = provider_options(&capabilities, &registered, "completionProvider");
        assert_eq!(
            options,
            json!({"triggerCharacters": ["."], "resolveProvider": true})
        );
    }

    /// A log outside a `<server>-<project>` directory writes no progress,
    /// and the run goes on.
    #[test]
    fn a_log_outside_the_servers_directory_writes_no_progress() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Progress::open(&dir.path().join("priming.log"), "vlie").is_none());
    }
}

mod completion {
    use serde_json::{Value, json};
    use vlie_bench_harness::facts::schema::Pos;
    use vlie_bench_servers::servers::scenarios::completion::{
        find_item, has_import_edit, is_incomplete, keystroke, listed_after_prefix, offset, pos_of,
        prefix, replace, statement_end, sync_kind, trigger_context, utf16_len,
    };

    #[test]
    fn a_keystroke_inserts_after_the_typed_characters_in_utf16_units() {
        let at = Pos(3, 10);
        assert_eq!(keystroke(at, "size", 1), (Pos(3, 10), "s".to_string()));
        assert_eq!(keystroke(at, "size", 3), (Pos(3, 12), "z".to_string()));
        // A character outside the basic plane takes two UTF-16 units.
        assert_eq!(keystroke(at, "𝒳ab", 2), (Pos(3, 12), "a".to_string()));
        assert_eq!(keystroke(at, "éab", 3), (Pos(3, 12), "b".to_string()));
    }

    #[test]
    fn typing_a_name_back_after_deleting_it_restores_the_text() {
        let text = "class A {\n  void f() { list.size(); }\n}\n";
        let at = Pos(1, 18);
        let mut edited = replace(text, at, at.shifted(utf16_len("size")), "").unwrap();
        assert_eq!(edited, "class A {\n  void f() { list.(); }\n}\n");
        for k in 1..=3 {
            let (insert_at, key) = keystroke(at, "size", k);
            edited = replace(&edited, insert_at, insert_at, &key).unwrap();
        }
        assert_eq!(edited, "class A {\n  void f() { list.siz(); }\n}\n");
        let cursor = at.shifted(3);
        assert_eq!(replace(&edited, cursor, cursor, "e").unwrap(), text);
    }

    #[test]
    fn an_offset_counts_utf16_units_and_rejects_a_position_past_the_line() {
        let text = "ab\n𝒳c\n";
        assert_eq!(offset(text, Pos(0, 2)), Some(2));
        assert_eq!(offset(text, Pos(1, 2)), Some(7));
        assert_eq!(offset(text, Pos(1, 3)), Some(8));
        assert_eq!(offset(text, Pos(0, 3)), None);
        assert_eq!(pos_of(text, 7), Pos(1, 2));
    }

    #[test]
    fn the_context_requeries_an_incomplete_list_and_names_a_listed_trigger() {
        let triggers = vec![".".to_string(), "@".to_string()];
        assert_eq!(
            trigger_context(Some('.'), &triggers, false),
            json!({"triggerKind": 2, "triggerCharacter": "."})
        );
        assert_eq!(
            trigger_context(Some(':'), &triggers, false),
            json!({"triggerKind": 1})
        );
        assert_eq!(
            trigger_context(Some('.'), &triggers, true),
            json!({"triggerKind": 3})
        );
        assert_eq!(trigger_context(None, &[], false), json!({"triggerKind": 1}));
    }

    #[test]
    fn a_statement_ends_at_its_first_semicolon_outside_brackets_and_strings() {
        let text = "a.b(x -> { y(); }, \";\") // ;\n  .c();\nd;";
        let end = statement_end(text, 0).unwrap();
        assert_eq!(&text[end - 3..=end], "c();");
        assert_eq!(statement_end("{ f(a.b) }", 6), None);
    }

    /// REQ-4012: a select inside a call's parentheses ends where the call's
    /// statement does, and one in a `for` header has no statement end.
    #[test]
    fn a_select_inside_parentheses_ends_with_its_statement() {
        let text = "{\n  g(f(a.b), c);\n}";
        let end = statement_end(text, text.find("b)").unwrap()).unwrap();
        assert_eq!(&text[end - 1..=end], ");");
        assert_eq!(end, text.find(");").unwrap() + 1);
        let header = "{\n  for (int i = 0; i < a.n; i++) {\n    x();\n  }\n}";
        assert_eq!(statement_end(header, header.find("n;").unwrap()), None);
    }

    /// REQ-4008: a resolve check asks again as the label's prefix is typed
    /// until the list holds the label, so a list cut by ranking measures no
    /// resolve failure.
    #[test]
    fn resolve_asks_after_a_prefix_that_keeps_the_label_listed() {
        let members = ["equals", "getA", "getB", "getC", "getZ", "hashCode"];
        let mut asked = Vec::new();
        let found = listed_after_prefix("getZ", |k| {
            asked.push(k);
            let typed = prefix("getZ", k);
            let items: Vec<Value> = members
                .iter()
                .filter(|m| m.starts_with(&typed))
                .take(3)
                .map(|m| json!({"label": m}))
                .collect();
            Some(json!({"isIncomplete": true, "items": items}))
        });
        assert_eq!(found, Some((4, json!({"label": "getZ"}))));
        assert_eq!(asked, [0, 1, 2, 3, 4]);
        let found = listed_after_prefix("equals", |_| Some(json!([{"label": "equals"}])));
        assert_eq!(found.map(|(k, _)| k), Some(0));
        assert_eq!(listed_after_prefix("gone", |_| Some(json!([]))), None);
    }

    #[test]
    fn a_sync_kind_reads_from_a_number_or_options() {
        assert_eq!(sync_kind(&json!({"textDocumentSync": 1})), 1);
        assert_eq!(sync_kind(&json!({"textDocumentSync": {"change": 2}})), 2);
        assert_eq!(sync_kind(&json!({})), 0);
    }

    #[test]
    fn an_item_naming_the_package_wins_and_its_import_edit_is_found() {
        let answer = json!({"isIncomplete": true, "items": [
            {"label": "List", "detail": "java.awt"},
            {"label": "List", "detail": "java.util",
             "additionalTextEdits": [{"newText": "import java.util.List;\n"}]},
        ]});
        let item = find_item(&answer, "List", "java.util").unwrap();
        assert!(has_import_edit(&item, "java.util"));
        assert!(!has_import_edit(&answer["items"][0], "java.util"));
        assert!(is_incomplete(&Ok(answer)));
    }
}

mod edits {
    use super::session::registration;
    use super::session::{Fixture, Outcomes};
    use serde_json::{Value, json};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use vlie_bench_harness::outcome::Outcome;
    use vlie_bench_servers::servers::scenarios::edits::{
        Doc, NEW_BUFFER_ERROR_LINE, NEW_BUFFER_USE_LINE, Watch, body_edit, braces, burst,
        change_kind, differing, error_lines, identifier_at, new_buffer_text,
        offers_workspace_diagnostics, offset_at, parameter_insertion, paste_and_undo, paste_block,
        position_at, pull, pull_until, run, save, save_options, sync_kinds, will_save_edits,
    };
    use vlie_bench_servers::servers::{Plan, catalog};

    /// REQ-3990: a server that registers its diagnostic provider after
    /// `initialized`, with `workspaceDiagnostics` in the registration's
    /// options, offers D5's request.
    #[test]
    fn workspace_diagnostics_are_offered_through_a_registration() {
        let registered = [registration(
            "textDocument/diagnostic",
            json!({"identifier": "vlie", "workspaceDiagnostics": true}),
        )];
        assert!(offers_workspace_diagnostics(&json!({}), &registered));
        let advertised = json!({"diagnosticProvider": {"workspaceDiagnostics": true}});
        assert!(offers_workspace_diagnostics(&advertised, &[]));
        let document_only = [registration(
            "textDocument/diagnostic",
            json!({"workspaceDiagnostics": false}),
        )];
        assert!(!offers_workspace_diagnostics(&json!({}), &document_only));
        assert!(!offers_workspace_diagnostics(&json!({}), &[]));
    }

    #[test]
    fn an_offset_and_a_position_convert_in_utf16_units() {
        let text = "ab\nx\u{1F600}y\nlast";
        let y = text.find('y').unwrap();
        assert_eq!(position_at(text, y), (1, 3));
        assert_eq!(offset_at(text, 1, 3), Some(y));
        assert_eq!(offset_at(text, 2, 0), Some(text.find("last").unwrap()));
        assert_eq!(offset_at(text, 0, 99), Some(2));
        assert_eq!(offset_at(text, 3, 0), None);
    }

    #[test]
    fn an_incremental_edit_sends_its_range_on_the_old_text() {
        let mut doc = test_doc("a\u{e9}b\ncd\n", false);
        let changes = doc.edit(3, 3, "X");
        assert_eq!(
            changes,
            json!([{"range": {"start": {"line": 0, "character": 2},
                "end": {"line": 0, "character": 2}}, "text": "X"}])
        );
        assert_eq!(doc.text(), "a\u{e9}Xb\ncd\n");
    }

    #[test]
    fn a_full_edit_sends_the_whole_new_text() {
        let mut doc = test_doc("abc", true);
        assert_eq!(doc.edit(1, 2, ""), json!([{"text": "ac"}]));
    }

    #[test]
    fn replacing_the_whole_text_sends_only_what_differs() {
        let mut doc = test_doc("one\ntwo\nthree\n", false);
        let changes = doc.replace_all("one\nTWO!\nthree\n");
        assert_eq!(
            changes[0]["range"]["start"],
            json!({"line": 1, "character": 0})
        );
        assert_eq!(
            changes[0]["range"]["end"],
            json!({"line": 1, "character": 3})
        );
        assert_eq!(changes[0]["text"], "TWO!");
        assert_eq!(doc.text(), "one\nTWO!\nthree\n");
    }

    #[test]
    fn an_edit_then_its_undo_returns_to_the_original() {
        let mut doc = test_doc("class A {\n}\n", false);
        doc.edit(10, 10, "  int x;\n");
        let undo = doc.replace_all("class A {\n}\n");
        assert_eq!(undo[0]["text"], "");
        assert_eq!(
            undo[0]["range"]["start"],
            json!({"line": 1, "character": 0})
        );
        assert_eq!(undo[0]["range"]["end"], json!({"line": 2, "character": 0}));
        assert_eq!(doc.text(), doc.original());
    }

    #[test]
    fn the_differing_part_keeps_to_character_boundaries() {
        assert_eq!(differing("x\u{e9}y", "x\u{e8}y"), (1, 3, 3));
        assert_eq!(differing("aaa", "aa"), (2, 3, 2));
        assert_eq!(differing("same", "same"), (4, 4, 4));
    }

    #[test]
    fn the_sync_kind_reads_as_a_number_or_an_options_object() {
        assert_eq!(change_kind(&json!({"textDocumentSync": 1})), 1);
        assert_eq!(change_kind(&json!({"textDocumentSync": {"change": 2}})), 2);
        assert_eq!(
            change_kind(&json!({"textDocumentSync": {"openClose": true}})),
            0
        );
        assert_eq!(change_kind(&json!({})), 0);
        assert_eq!(sync_kinds(1), vec![true]);
        assert_eq!(sync_kinds(2), vec![false, true]);
        assert!(sync_kinds(0).is_empty());
    }

    #[test]
    fn the_save_options_read_whether_the_text_is_wanted() {
        let caps = |save: Value| json!({"textDocumentSync": {"change": 2, "save": save}});
        assert_eq!(save_options(&caps(json!(true))), Some(false));
        assert_eq!(
            save_options(&caps(json!({"includeText": true}))),
            Some(true)
        );
        assert_eq!(save_options(&caps(json!(false))), None);
        assert_eq!(save_options(&json!({"textDocumentSync": 2})), None);
    }

    #[test]
    fn a_parameter_goes_after_the_paren_with_a_comma_when_needed() {
        let text = "class A {\n  void f(int a) {}\n  void g( ) {}\n}\n";
        let f = parameter_insertion(text, vlie_bench_harness::facts::schema::Pos(1, 7)).unwrap();
        assert_eq!(&text[..f.0], "class A {\n  void f(");
        assert_eq!(f.1, "int vlieBenchAdded, ");
        let g = parameter_insertion(text, vlie_bench_harness::facts::schema::Pos(2, 7)).unwrap();
        assert_eq!(g.1, "int vlieBenchAdded");
    }

    #[test]
    fn the_paste_block_has_the_count_and_balanced_braces() {
        let a = "package p;\nclass A {\n  void f() {\n    x();\n  }\n}\n";
        let b = "class B {\n  int y;\n}\n";
        let block = paste_block(&[a, b], 10);
        assert_eq!(block.lines().count(), 10);
        assert_eq!(braces(&block), 0);
        assert!(block.starts_with("  void f() {\n    x();\n  }\n  int y;\n"));
        let cut = paste_block(&[a], 2);
        assert_eq!(cut, "  void f() {\n}\n");
    }

    fn class_a() -> (&'static str, &'static str, Vec<Value>) {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 2, 1],
            "access": "public", "static": false, "top": true});
        let scope = json!({"k": "scope", "file": "A.java", "pos": [1, 4], "locals": [],
            "fields": ["x"]});
        let supers = json!({"k": "super", "file": "A.java", "sym": "p.A", "name": "A",
            "kind": "class", "name_range": [0, 6, 0, 7], "supers": [], "body_end": [2, 0],
            "overridable": ["run"]});
        (
            "A.java",
            "class A {\n    int x;\n}\n",
            vec![decl, scope, supers],
        )
    }

    /// REQ-3944: a crash is a crash in every edit scenario, also when the
    /// scenario finds it as it opens a file or asks for a reference answer.
    #[test]
    fn every_edit_scenario_of_a_dead_server_records_a_crash() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": {"change": 2, "save": true},
            "foldingRangeProvider": true, "documentSymbolProvider": true,
            "diagnosticProvider": {}});
        let mut session = fixture.dead_session(capabilities);
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run('C', &mut session, &plan);
        run('D', &mut session, &plan);
        for id in [
            "C1", "C5", "C6", "C7", "C8", "C9", "C10", "C11", "D1", "D3", "D4",
        ] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3944: C7's body records C8 as well, also when the server is gone
    /// before the file opens.
    #[test]
    fn a_paste_into_a_dead_server_is_a_crash_of_its_undo_too() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let mut session = fixture.dead_session(json!({"textDocumentSync": 2}));
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        paste_and_undo(&mut session, &plan, catalog::find("C7").unwrap(), 0);
        for id in ["C7", "C8"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3944: a server that crashes on the planted error never gives the
    /// diagnostics of its fix, which isn't a project without a site.
    #[test]
    fn a_crash_on_the_planted_error_is_a_crash_of_its_fix_too() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": 2, "diagnosticProvider": {}});
        let mut session = fixture.session(capabilities, |_| None);
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        body_edit(&mut session, &plan, catalog::find("D1").unwrap(), 0);
        for id in ["D1", "D4"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-3943: a file with a class in it has a fold and a symbol, so an
    /// empty list is a wrong answer that arrives faster than a right one.
    #[test]
    fn an_empty_syntax_answer_is_no_keystroke_time() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let capabilities = json!({"textDocumentSync": 2, "foldingRangeProvider": true});
        let mut session = fixture.session(capabilities, |_| Some(Ok(json!([]))));
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        burst(&mut session, &plan, catalog::find("C10").unwrap(), 0);
        assert_eq!(session.outcomes("C10"), [Outcome::Failed]);
    }

    /// The protocol applies edits at one position in their array order.
    #[test]
    fn inserts_at_one_position_keep_their_order() {
        let (name, text, facts) = class_a();
        let fixture = Fixture::new(&[(name, text)], &facts);
        let at = json!({"line": 0, "character": 0});
        let insert = |text: &str| json!({"range": {"start": at, "end": at}, "newText": text});
        let edits = json!([insert("a"), insert("b")]);
        let mut session = fixture.session(json!({}), move |_| Some(Ok(edits.clone())));
        let mut doc = Doc::open(&mut session, &fixture.dir.path().join(name), false).unwrap();
        will_save_edits(&mut session, catalog::find("C9").unwrap(), 0, &mut doc);
        assert_eq!(doc.text(), format!("ab{text}"));
    }

    /// C9 writes its error to the clone every later scenario and session
    /// reads, so it takes it out again although the server crashed.
    #[test]
    fn a_save_leaves_the_file_as_it_was_when_the_server_crashes() {
        let text = "class A {\n    int x;\n}\n";
        let scope = json!({"k": "scope", "file": "A.java", "pos": [1, 4], "locals": [],
            "fields": ["x"]});
        let fixture = Fixture::new(&[("A.java", text)], &[scope]);
        let capabilities = json!({"textDocumentSync": {"change": 2, "save": true},
            "diagnosticProvider": {}});
        let mut session = fixture.session(capabilities, |_| None);
        let plan = Plan {
            positions: 1,
            ..Plan::default()
        };
        save(&mut session, &plan, catalog::find("C9").unwrap(), 0);
        assert_eq!(session.outcomes("C9"), [Outcome::Crashed]);
        let left = std::fs::read_to_string(fixture.dir.path().join("A.java")).unwrap();
        assert_eq!(left, text);
    }

    /// A pull that passes after the limit is late, however long one request
    /// may take.
    #[test]
    fn a_pull_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.session(json!({"diagnosticProvider": {}}), |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!({"items": []})))
        });
        let watches = [Watch::new("file:///p/A.java".to_string(), None, |_| true)];
        let deadline = Instant::now() + Duration::from_millis(50);
        let waited = pull_until(&mut session, &watches, &mut [None], &mut None, deadline);
        assert_eq!(waited, Err(Outcome::Timeout));
        let pulled = pull(&mut session, "file:///p/A.java", Duration::from_millis(50));
        assert_eq!(pulled, Err(Outcome::Timeout));
    }

    #[test]
    fn a_new_buffer_uses_the_type_and_errs_on_its_lines() {
        let text = new_buffer_text("// c\npackage a.b;\nclass T {}\n", "N", "T");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "package a.b;");
        assert_eq!(lines[NEW_BUFFER_USE_LINE as usize], "    T vlieBenchUse;");
        assert!(lines[NEW_BUFFER_ERROR_LINE as usize].contains("\"text\""));
    }

    #[test]
    fn error_lines_read_pull_reports_and_pushes() {
        let error = |line: u64, severity: u64| {
            json!({"severity": severity, "range": {"start": {"line": line, "character": 0},
                "end": {"line": line, "character": 1}}})
        };
        let pulled = json!({"kind": "full", "items": [error(3, 1), error(4, 2)]});
        let pushed = json!({"uri": "file:///a", "diagnostics": [error(7, 1)]});
        assert_eq!(error_lines(&pulled), BTreeSet::from([3]));
        assert_eq!(error_lines(&pushed), BTreeSet::from([7]));
    }

    #[test]
    fn an_identifier_ends_at_its_first_other_character() {
        assert_eq!(identifier_at("x.size()", 2), "size");
        assert_eq!(identifier_at("x.$a_1;", 2), "$a_1");
    }

    fn test_doc(text: &str, full: bool) -> Doc {
        Doc::new(
            "file:///A.java".to_string(),
            PathBuf::from("/A.java"),
            text.to_string(),
            full,
        )
    }
}

mod requests {
    use super::session::{Fixture, Outcomes};
    use serde_json::json;
    use vlie_bench_harness::outcome::Outcome;
    use vlie_bench_servers::servers::Plan;
    use vlie_bench_servers::servers::scenarios::requests::{evenly, run};

    fn plan() -> Plan {
        Plan {
            rounds: 1,
            positions: 2,
            ..Plan::default()
        }
    }

    /// A server that is gone crashed, whatever the scenario did first: no
    /// file drops out and no sample counts as the server's error (REQ-3944).
    #[test]
    fn every_scenario_of_a_dead_server_records_a_crash() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 2, 1],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class A {\n\n}\n")], &[decl]);
        let capabilities = json!({"documentSymbolProvider": true, "workspaceSymbolProvider": true,
            "documentFormattingProvider": true, "foldingRangeProvider": true,
            "inlayHintProvider": true});
        let mut session = fixture.dead_session(capabilities);
        for group in ['H', 'J', 'K', 'L'] {
            run(group, &mut session, &plan());
        }
        for id in ["H1", "H2", "H3", "H6", "J1", "J4", "K1", "L1"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    #[test]
    fn evenly_takes_the_first_the_last_and_spaced_items() {
        let items: Vec<u32> = (0..10).collect();
        assert_eq!(evenly(&items, 4), vec![0, 3, 6, 9]);
        assert_eq!(evenly(&items, 1), vec![0]);
        assert_eq!(evenly(&items[..2], 5), vec![0, 1]);
        assert!(evenly(&items, 0).is_empty());
    }
}

mod formatting {
    use super::session::Fixture;
    use super::session::registration;
    use serde_json::{Value, json};
    use vlie_bench_harness::{facts::schema::Pos, outcome::Outcome};
    use vlie_bench_servers::servers::scenarios::requests::formatting::{
        format_twice, method_lines, on_type_triggers, plant,
    };
    use vlie_bench_servers::servers::scenarios::requests::text::lsp_range;

    /// REQ-3990: a server that registers on-type formatting after
    /// `initialized` formats on the characters the registration names.
    #[test]
    fn on_type_triggers_are_read_from_a_registration() {
        let registered = [registration(
            "textDocument/onTypeFormatting",
            json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]}),
        )];
        let mut triggers = on_type_triggers(&json!({}), &registered);
        triggers.sort();
        assert_eq!(triggers, ["\n", "}"]);
        let advertised = json!({"documentOnTypeFormattingProvider":
            {"firstTriggerCharacter": ";"}});
        assert_eq!(on_type_triggers(&advertised, &[]), [";"]);
        assert!(on_type_triggers(&json!({}), &[]).is_empty());
    }

    /// J1 on a file the server is told isn't formatted: `answers` in turn.
    fn formatted(answers: Vec<Value>) -> (Outcome, Option<f64>) {
        let fixture = Fixture::new(&[("A.java", TEXT)], &[]);
        let mut answers = answers.into_iter();
        let mut session = fixture.session(json!({}), move |request| {
            assert_eq!(request["method"], "textDocument/formatting");
            answers.next().map(Ok)
        });
        let spec = vlie_bench_servers::servers::catalog::find("J1").unwrap();
        format_twice(&mut session, spec, &fixture.dir.path().join("A.java"))
    }

    /// REQ-3943: a formatter that returns nothing whatever it's given leaves
    /// the second pass empty too, and it formatted nothing.
    #[test]
    fn formatting_passes_only_when_it_changes_a_file_that_needs_it() {
        for nothing in [json!([]), Value::Null] {
            let sample = formatted(vec![nothing.clone(), nothing]);
            assert_eq!(sample.0, Outcome::Failed);
        }
        let planted = plant(TEXT, 0, ";").unwrap();
        let line = planted.line;
        let fix = json!([{"range": lsp_range(Pos(line, 0), Pos(line, 7)), "newText": ""}]);
        assert_eq!(formatted(vec![fix, json!([])]).0, Outcome::Passed);
    }

    #[test]
    fn a_method_spans_its_line_to_its_closing_brace() {
        let text = "class A {\n  void f() {\n    if (x) { y(); }\n  }\n  abstract void g();\n}\n";
        assert_eq!(method_lines(text, Pos(1, 7)), Some((1, 3)));
        assert_eq!(method_lines(text, Pos(4, 16)), None);
    }

    const TEXT: &str = "class A {\n  void f() {\n    int x = 1;\n    g(x,\n      2);\n  }\n}\n";

    #[test]
    fn a_semicolon_deviation_indents_a_whole_statement_seven_more_spaces() {
        let planted = plant(TEXT, 2, ";").unwrap();
        assert_eq!(planted.line, 2);
        assert_eq!(planted.at, Pos(2, 21));
        assert!(planted.text.contains("\n           int x = 1;\n"));
        assert_eq!(planted.width, 4);
        // The continuation `2);` ends a statement that starts above it.
        assert_eq!(plant(TEXT, 3, ";"), None);
    }

    /// REQ-4006: a newline typed after a statement leaves every other line
    /// alone (REQ-9972), so J3 judges the new, empty line: its indentation
    /// must match the statement's.
    #[test]
    fn a_newline_is_judged_by_the_new_lines_indentation() {
        let planted = plant(TEXT, 0, "\n").unwrap();
        assert_eq!(planted.at, Pos(3, 0));
        assert_eq!(planted.line, 3);
        assert!(planted.text.contains("\n    int x = 1;\n\n    g(x,"));
        assert_eq!((planted.content.as_str(), planted.width), ("", 4));
        let indent = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "    "}]);
        let tab = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "\t"}]);
        let shallow = json!([{"range": lsp_range(Pos(3, 0), Pos(3, 0)), "newText": "  "}]);
        assert!(planted.fixed_by(indent.as_array().unwrap()));
        assert!(planted.fixed_by(tab.as_array().unwrap()));
        assert!(!planted.fixed_by(shallow.as_array().unwrap()));
        assert!(!planted.fixed_by(&[]));
    }

    #[test]
    fn a_brace_deviation_moves_a_nested_brace_to_column_zero() {
        let planted = plant(TEXT, 0, "}").unwrap();
        assert_eq!((planted.line, planted.at, planted.width), (5, Pos(5, 1), 2));
        assert!(planted.text.contains("      2);\n}\n}\n"));
    }

    #[test]
    fn the_deviation_is_fixed_only_by_edits_restoring_the_indentation() {
        let planted = plant(TEXT, 2, ";").unwrap();
        let restore = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 7)), "newText": ""}]);
        let reindent = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 11)), "newText": "\t"}]);
        let partial = json!([{"range": lsp_range(Pos(2, 0), Pos(2, 3)), "newText": ""}]);
        assert!(planted.fixed_by(restore.as_array().unwrap()));
        assert!(planted.fixed_by(reindent.as_array().unwrap()));
        assert!(!planted.fixed_by(partial.as_array().unwrap()));
        assert!(!planted.fixed_by(&[]));
    }
}

mod hints {
    use super::session::{Fixture, Outcomes};
    use serde_json::json;
    use vlie_bench_harness::{facts::schema::Pos, outcome::Outcome};
    use vlie_bench_servers::servers::scenarios::requests::hints::{
        inline_value_lines, inline_value_params, run,
    };
    use vlie_bench_servers::servers::{Plan, scenarios::requests::text::lsp_range};

    /// REQ-3944: a server that crashed gave no item to resolve because it
    /// crashed, not because it offers none.
    #[test]
    fn a_dead_server_s_resolves_are_crashes() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let resolves = json!({"resolveProvider": true});
        let mut session = fixture
            .dead_session(json!({"inlayHintProvider": resolves, "codeLensProvider": resolves}));
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run(&mut session, &plan);
        for id in ["L1", "L2", "L3", "L4"] {
            assert_eq!(session.outcomes(id), [Outcome::Crashed], "{id}");
        }
    }

    /// REQ-4006: the request asks about five lines on each side, stopped on
    /// the site's line alone, as a debugger stopped there sends it.
    #[test]
    fn inline_values_ask_about_five_lines_on_each_side_stopped_on_one() {
        assert_eq!(inline_value_lines(Pos(12, 4)), (7, 17));
        assert_eq!(inline_value_lines(Pos(2, 0)), (0, 7));
        let params = inline_value_params("file:///a", Pos(12, 4), 30);
        assert_eq!(params["range"]["start"]["line"], 7);
        assert_eq!(params["range"]["end"]["line"], 17);
        assert_eq!(
            params["context"]["stoppedLocation"],
            lsp_range(Pos(12, 0), Pos(12, 30))
        );
    }
}

mod navigation {
    use std::path::PathBuf;

    use vlie_bench_harness::facts::positions::{Expected, Site};
    use vlie_bench_harness::facts::positions::{Location, Target};
    use vlie_bench_harness::facts::schema::{Pos, Span};
    use vlie_bench_servers::servers::scenarios::requests::navigation::common_name_sites;

    fn site(name: &str, decl_line: u32, uses: usize) -> Site {
        let at = |line| Location {
            file: PathBuf::from("/p/A.java"),
            range: Span(line, 0, line, 1),
        };
        Site {
            file: PathBuf::from("/p/A.java"),
            position: Pos(uses as u32, 0),
            expected: Expected::Target(Target {
                name: name.to_string(),
                location: Some(at(decl_line)),
                class_name: None,
                type_text: None,
                occurrences: (0..uses).map(|i| at(100 + i as u32)).collect(),
            }),
        }
    }

    #[test]
    fn the_common_name_is_the_one_most_methods_declare() {
        let sites = vec![
            site("get", 1, 2),
            site("get", 2, 9),
            site("get", 3, 4),
            site("parse", 4, 50),
            site("parse", 4, 50),
        ];
        let picked = common_name_sites(sites, 2);
        let uses: Vec<u32> = picked.iter().map(|s| s.position.line()).collect();
        assert_eq!(uses, vec![9, 4]);
    }
}

mod refactoring {
    use super::session::{Fixture, Outcomes};
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use vlie_bench_harness::{
        facts::{positions::Location, schema::Pos},
        outcome::Outcome,
    };
    use vlie_bench_servers::servers::scenarios::requests::refactoring::{
        UNUSED_IMPORT, adds_back, blank_line, call_range, inserts, is_deferred, offers_extract,
        removes_planted, renames_exactly, run, wait_error,
    };
    use vlie_bench_servers::servers::{Plan, scenarios::requests::text::lsp_range};

    /// An error pulled after the limit is late, however long one request may
    /// take.
    #[test]
    fn an_error_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let error = json!({"severity": 1, "range": lsp_range(Pos(0, 0), Pos(0, 1))});
        let mut session = fixture.session(json!({"diagnosticProvider": {}}), move |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!({"items": [error]})))
        });
        let limit = Duration::from_millis(50);
        let waited = wait_error(&mut session, "file:///p/A.java", 0, Instant::now(), limit);
        assert_eq!(waited, Err(Outcome::Timeout));
    }

    /// REQ-3944: no action came without its edit because the server crashed,
    /// so there is no telling what it offers.
    #[test]
    fn a_dead_server_s_action_resolve_is_a_crash() {
        let fixture = Fixture::new(&[], &[]);
        let offered = json!({"codeActionProvider": {"resolveProvider": true}});
        let mut session = fixture.dead_session(offered);
        run(&mut session, &Plan::default());
        assert_eq!(session.outcomes("I6"), [Outcome::Crashed]);
    }

    /// JDT LS answers a rename of two neighbouring occurrences with one edit
    /// across both; the text it leaves is the rename's, so it passes.
    #[test]
    fn a_rename_passes_by_the_text_it_leaves_whatever_its_edits() {
        let text = "int t = 1;\nt = 2;\nint u = 3;\n";
        let occurrences = [
            Location {
                file: PathBuf::from("/p/A.java"),
                range: vlie_bench_harness::facts::schema::Span(0, 4, 0, 5),
            },
            Location {
                file: PathBuf::from("/p/A.java"),
                range: vlie_bench_harness::facts::schema::Span(1, 0, 1, 1),
            },
        ];
        let read = |_: &Path| Some(text.to_string());
        let one = |range: Value, new_text: &str| {
            json!({"documentChanges": [{"textDocument": {"uri": "file:///p/A.java", "version": null},
                "edits": [{"range": range, "newText": new_text}]}]})
        };
        let merged = one(lsp_range(Pos(0, 4), Pos(1, 1)), "tRenamed = 1;\ntRenamed");
        assert!(renames_exactly(&merged, &occurrences, "tRenamed", read).is_some());
        let missed = one(lsp_range(Pos(0, 4), Pos(0, 5)), "tRenamed");
        assert!(renames_exactly(&missed, &occurrences, "tRenamed", read).is_none());
        let wider = one(
            lsp_range(Pos(0, 4), Pos(2, 5)),
            "tRenamed = 1;\ntRenamed = 2;\nint u",
        );
        assert!(renames_exactly(&wider, &occurrences, "tRenamed", read).is_some());
        let unrelated = one(
            lsp_range(Pos(0, 4), Pos(2, 5)),
            "tRenamed = 1;\ntRenamed = 2;\nint uRenamed",
        );
        assert!(renames_exactly(&unrelated, &occurrences, "tRenamed", read).is_none());
    }

    /// REQ-4002: a server may offer several types of one simple name in any
    /// order, so the fix passes when any deferred candidate, once resolved,
    /// inserts the expected import.
    #[test]
    fn the_import_fix_passes_when_any_candidate_inserts_the_import() {
        let file = Path::new("/p/A.java");
        let candidate = |n: u32, package: &str| json!({"title": format!("Import 'Node' ({package})"), "data": {"id": n}});
        let answer = json!([
            candidate(1, "javax.swing.tree"),
            candidate(2, "org.w3c.dom")
        ]);
        let resolve = |action: &Value| {
            let title = action["title"].as_str()?;
            let package = title.split(['(', ')']).nth(1)?;
            let edit = json!({"changes": {"file:///p/A.java": [{"range":
                lsp_range(Pos(1, 0), Pos(1, 0)), "newText": format!("import {package}.Node;\n")}]}});
            Some(json!({"title": title, "edit": edit}))
        };
        assert!(adds_back(
            &answer,
            file,
            "import org.w3c.dom.Node",
            "Node",
            resolve
        ));
        assert!(!adds_back(
            &answer,
            file,
            "import java.util.Node",
            "Node",
            resolve
        ));
    }

    /// REQ-4004: I5 asks for an extraction only of a server whose code
    /// actions name the extract kind or the whole refactor kind.
    #[test]
    fn extract_is_offered_only_under_an_extract_or_refactor_kind() {
        let kinds = |k: Value| json!({"codeActionKinds": k, "resolveProvider": true});
        assert!(offers_extract(&kinds(json!([
            "quickfix",
            "refactor.extract"
        ]))));
        assert!(offers_extract(&kinds(json!(["refactor"]))));
        assert!(offers_extract(&kinds(json!(["refactor.extract.variable"]))));
        assert!(!offers_extract(&kinds(json!([
            "quickfix",
            "source.organizeImports",
            "refactor.inline"
        ]))));
        assert!(!offers_extract(&json!({})));
    }

    #[test]
    fn a_blank_line_keeps_every_other_line_in_place() {
        let text = "package a;\nimport b.C;\nclass A {}\n";
        assert_eq!(
            blank_line(text, 1).as_deref(),
            Some("package a;\n\nclass A {}\n")
        );
    }

    #[test]
    fn a_call_range_spans_an_unqualified_call_only() {
        let text = "    int x = size(of(a), b) + 1;\n    y = list.size();\n";
        assert_eq!(
            call_range(text, Pos(0, 12)),
            Some(lsp_range(Pos(0, 12), Pos(0, 26)))
        );
        assert_eq!(call_range(text, Pos(1, 13)), None);
    }

    #[test]
    fn an_action_edit_is_found_in_the_action_or_its_command() {
        let edit = json!({"changes": {"file:///p/A.java": [{"range": lsp_range(Pos(0, 0), Pos(0, 0)),
            "newText": "import b.C;\n"}]}});
        let literal = json!({"title": "Import C", "edit": edit});
        let command = json!({"title": "Import C", "command": "java.apply.workspaceEdit",
            "arguments": [edit]});
        let deferred = json!({"title": "Import C", "data": {"id": 1}});
        let file = Path::new("/p/A.java");
        assert!(inserts(&literal, file, "import b.C"));
        assert!(inserts(&command, file, "import b.C"));
        assert!(!is_deferred(&literal));
        assert!(!is_deferred(&command));
        assert!(is_deferred(&deferred));
        let removing = json!({"edit": {"changes": {"file:///p/A.java": [{"range":
            lsp_range(Pos(1, 0), Pos(2, 0)), "newText": ""}]}}});
        let text = format!("package a;\n{UNUSED_IMPORT}\nclass A {{}}\n");
        assert!(removes_planted(&removing, file, &text));
        assert!(!removes_planted(&literal, file, &text));
    }
}

mod symbols {
    use serde_json::Value;

    use super::session::{Fixture, Outcomes};
    use serde_json::json;
    use vlie_bench_harness::{facts::positions::Category, outcome::Outcome};
    use vlie_bench_servers::servers::Plan;
    use vlie_bench_servers::servers::scenarios::requests::symbols::{broad_queries, run};

    /// REQ-3943: the empty query asks for every symbol and the letter for
    /// those most types start with, so no symbol answers neither.
    #[test]
    fn a_broad_query_passes_only_with_a_symbol() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "A",
            "owner": "p", "sym": "p.A", "name_range": [0, 6, 0, 7], "range": [0, 0, 0, 10],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class A {}")], &[decl]);
        let types = fixture.facts.positions(Category::TopLevelType, usize::MAX);
        let plan = Plan {
            rounds: 1,
            ..Plan::default()
        };
        let outcomes = |answer: Value| {
            let offered = json!({"workspaceSymbolProvider": true});
            let mut session = fixture.session(offered, move |_| Some(Ok(answer.clone())));
            broad_queries(&mut session, &plan, &types);
            session.outcomes("H6")
        };
        // The number of symbols is a row of its own, which always passes.
        assert!(outcomes(json!([])).contains(&Outcome::Failed));
        assert!(outcomes(Value::Null).contains(&Outcome::Failed));
        let symbol = json!([{"name": "A", "kind": 5, "location": {"uri": "file:///p/A.java"}}]);
        assert_eq!(outcomes(symbol), [Outcome::Passed]);
    }

    /// REQ-4012: a name of three letters is its own prefix, so its site is
    /// recorded as one with nothing to ask.
    #[test]
    fn a_name_too_short_for_a_prefix_has_no_site() {
        let decl = json!({"k": "decl", "file": "A.java", "kind": "class", "name": "App",
            "owner": "p", "sym": "p.App", "name_range": [0, 6, 0, 9], "range": [0, 0, 0, 12],
            "access": "public", "static": false, "top": true});
        let fixture = Fixture::new(&[("A.java", "class App {}")], &[decl]);
        let offered = json!({"workspaceSymbolProvider": true});
        let mut session = fixture.session(offered, |_| Some(Ok(json!([{"name": "App"}]))));
        let plan = Plan {
            rounds: 1,
            positions: 1,
            ..Plan::default()
        };
        run(&mut session, &plan);
        assert_eq!(session.outcomes("H4"), [Outcome::NoSite]);
        assert_eq!(session.outcomes("H3"), [Outcome::Passed]);
    }
}

mod text {
    use serde_json::json;

    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use vlie_bench_harness::facts::schema::Pos;
    use vlie_bench_servers::servers::scenarios::requests::text::{
        abbreviation, apply_edits, apply_token_delta, apply_workspace_edit, decode_tokens,
        edits_for, first_uri, lsp_range, offset, position, uri_kind, uri_names_class,
    };

    fn edit(l: u32, c: u32, el: u32, ec: u32, new_text: &str) -> Value {
        json!({"range": lsp_range(Pos(l, c), Pos(el, ec)), "newText": new_text})
    }

    #[test]
    fn an_offset_counts_utf16_columns_and_clamps_at_the_line_end() {
        let text = "ab\r\n\u{1F600}x\nlast";
        assert_eq!(offset(text, Pos(0, 1)), Some(1));
        assert_eq!(offset(text, Pos(0, 9)), Some(2));
        assert_eq!(offset(text, Pos(1, 2)), Some(8));
        assert_eq!(offset(text, Pos(2, 4)), Some(text.len()));
        assert_eq!(offset(text, Pos(3, 0)), None);
        assert_eq!(position(text, 8), Pos(1, 2));
    }

    #[test]
    fn text_edits_apply_against_the_original_text() {
        let text = "class A {\n  int x;\n}\n";
        let edits = [
            edit(1, 0, 1, 2, "    "),
            edit(0, 6, 0, 7, "B"),
            edit(2, 1, 2, 1, " // end"),
        ];
        assert_eq!(
            apply_edits(text, &edits).as_deref(),
            Some("class B {\n    int x;\n} // end\n")
        );
        let inserts = [edit(0, 0, 0, 0, "a"), edit(0, 0, 0, 0, "b")];
        assert_eq!(apply_edits("x", &inserts).as_deref(), Some("abx"));
        let overlapping = [edit(0, 0, 0, 3, ""), edit(0, 2, 0, 4, "")];
        assert_eq!(apply_edits("abcdef", &overlapping), None);
        assert_eq!(apply_edits("x", &[edit(4, 0, 4, 1, "")]), None);
    }

    #[test]
    fn a_workspace_edit_applies_to_each_file_it_names() {
        let answer = json!({
            "changes": {"file:///p/A.java": [edit(0, 4, 0, 5, "y")]},
            "documentChanges": [{"textDocument": {"uri": "file:///p/B.java", "version": 3},
                "edits": [edit(1, 0, 1, 1, "y")]}, {"kind": "create", "uri": "file:///p/C.java"}],
        });
        let read = |p: &Path| match p.to_str()? {
            "/p/A.java" => Some("int x;".to_string()),
            "/p/B.java" => Some("f(\nx);".to_string()),
            _ => None,
        };
        let applied = apply_workspace_edit(&answer, read).unwrap();
        assert_eq!(
            applied,
            vec![
                (PathBuf::from("/p/A.java"), "int y;".to_string()),
                (PathBuf::from("/p/B.java"), "f(\ny);".to_string()),
            ]
        );
        assert_eq!(edits_for(&answer, Path::new("/p/B.java")).len(), 1);
        let unreadable = json!({"changes": {"file:///p/Z.java": [edit(0, 0, 0, 0, "")]}});
        assert_eq!(apply_workspace_edit(&unreadable, read), None);
    }

    #[test]
    fn a_token_delta_applies_to_the_previous_data() {
        let previous = [0, 0, 3, 1, 0, 1, 2, 4, 2, 0];
        let edits = [
            json!({"start": 5, "deleteCount": 5, "data": [2, 0, 1, 1, 0]}),
            json!({"start": 0, "deleteCount": 0, "data": [0, 0, 1, 0, 0]}),
        ];
        assert_eq!(
            apply_token_delta(&previous, &edits),
            Some(vec![0, 0, 1, 0, 0, 0, 0, 3, 1, 0, 2, 0, 1, 1, 0])
        );
        let past = [json!({"start": 8, "deleteCount": 5})];
        assert_eq!(apply_token_delta(&previous, &past), None);
        assert_eq!(
            decode_tokens(&previous),
            Some(vec![(0, 0, 3, 1, 0), (1, 2, 4, 2, 0)])
        );
        assert_eq!(
            decode_tokens(&[0, 4, 1, 0, 0, 0, 3, 1, 0, 0]),
            Some(vec![(0, 4, 1, 0, 0), (0, 7, 1, 0, 0)])
        );
        assert_eq!(decode_tokens(&[0, 1]), None);
    }

    #[test]
    fn an_abbreviation_is_the_capital_letters() {
        assert_eq!(abbreviation("ObjectMapper").as_deref(), Some("OM"));
        assert_eq!(abbreviation("JsonParserBase").as_deref(), Some("JPB"));
        assert_eq!(abbreviation("Util"), None);
    }

    #[test]
    fn a_definition_uri_names_its_class_and_kind() {
        let jdt = "jdt://contents/jackson-core-2.18.jar/com.fasterxml.jackson.core/\
                   JsonParser.class?=jackson-databind/%5C/m2";
        let source = "file:///home/u/.cache/src/com/fasterxml/jackson/core/JsonParser.java";
        let decompiled = "file:///tmp/decompiled/java/util/Map.class";
        assert!(uri_names_class(
            jdt,
            "com.fasterxml.jackson.core.JsonParser"
        ));
        assert!(uri_names_class(
            source,
            "com.fasterxml.jackson.core.JsonParser$Feature"
        ));
        assert!(uri_names_class(decompiled, "java.util.Map"));
        assert!(!uri_names_class(source, "com.fasterxml.jackson.core.Json"));
        assert!(!uri_names_class(decompiled, "java.lang.Map"));
        // `HashMap` ends in `Map`, and no class at all is in every name.
        let longer = "file:///tmp/decompiled/java/util/HashMap.class";
        assert!(!uri_names_class(longer, "java.util.Map"));
        assert!(!uri_names_class(source, ""));
        assert_eq!(uri_kind(jdt), "jdt");
        assert_eq!(uri_kind(source), "file .java");
        assert_eq!(uri_kind(decompiled), "file .class");
        assert_eq!(
            first_uri(&json!([{"targetUri": "jdt://x", "targetRange": {}}])),
            Some("jdt://x")
        );
    }
}

mod stress {
    use serde_json::json;
    use vlie_bench_harness::facts::schema::Pos;
    use vlie_bench_servers::servers::scenarios::stress::{full_sync, offset, position_of};

    #[test]
    fn an_offset_counts_utf16_columns_and_clamps_to_the_line() {
        let text = "ab\nx\u{1F600}y\nz";
        assert_eq!(offset(text, Pos(0, 1)), 1);
        assert_eq!(offset(text, Pos(1, 3)), 3 + 1 + 4);
        assert_eq!(offset(text, Pos(0, 9)), 2);
        assert_eq!(offset(text, Pos(9, 0)), text.len());
        assert_eq!(position_of(text, 3 + 1 + 4), Pos(1, 3));
    }

    #[test]
    fn whole_document_sync_is_told_from_either_form() {
        assert!(full_sync(&json!({"textDocumentSync": 1})));
        assert!(full_sync(&json!({"textDocumentSync": {"change": 1}})));
        assert!(!full_sync(&json!({"textDocumentSync": {"change": 2}})));
    }
}

mod broken {
    use serde_json::json;
    use vlie_bench_harness::{
        facts::positions::{Expected, Site},
        outcome::Outcome,
    };
    use vlie_bench_servers::servers::scenarios::stress::broken::{
        Break, Case, broken, broken_copy, error_at_or_after, first_method_close, is_method_header,
    };
    use vlie_bench_servers::servers::{catalog, scenarios::stress::position_of};

    const SOURCE: &str = "package p;\n\
        // a { brace in a comment\n\
        class A {\n\
        \x20   String s = \"{\";\n\
        \x20   int f(int x) {\n\
        \x20       if (x > 0) { return 1; }\n\
        \x20       return x;\n\
        \x20   }\n\
        \x20   void g() {\n\
        \x20       int y = 2;\n\
        \x20       s.length();\n\
        \x20   }\n\
        }\n";

    /// REQ-3945: each figure is read from a request the server offers.
    #[test]
    fn a_request_a_server_does_not_offer_is_not_sent_for_a_broken_copy() {
        use super::session::{Fixture, Outcomes};
        let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
        let offered = json!({"diagnosticProvider": {}});
        let mut session = fixture.session(offered, |request| {
            let asked = request["method"] == "textDocument/diagnostic";
            let error = |line: u32| {
                json!({"severity": 1, "range": {
                "start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}})
            };
            asked.then(|| Ok(json!({"items": [error(6), error(9)]})))
        });
        let case = Case {
            file: fixture.dir.path().join("A.java"),
            text: SOURCE.to_string(),
            symbols: Expected::Symbols(vec!["A".to_string()]),
            member: Site {
                file: fixture.dir.path().join("A.java"),
                position: position_of(SOURCE, member()),
                expected: Expected::Label("length".to_string()),
            },
        };
        let spec = catalog::find("P1").unwrap();
        broken_copy(&mut session, spec, &case, Break::Semicolon, 0);
        let mut outcomes = session.outcomes("P1");
        outcomes.sort();
        assert_eq!(outcomes, [Outcome::Passed, Outcome::NotOffered]);
    }

    fn member() -> usize {
        SOURCE.find("length").unwrap()
    }

    #[test]
    fn the_brace_copy_drops_the_first_methods_closing_brace() {
        let (copy, line) = broken(SOURCE, Break::Brace, member()).unwrap();
        // The brace is on line 7; the token before it ends line 6, where a
        // parser expecting the brace reports.
        assert_eq!(line, 6);
        assert_eq!(copy.lines().nth(7), Some("    "));
        assert_eq!(copy.len(), SOURCE.len() - 1);
        assert_eq!(copy.matches('}').count() + 1, SOURCE.matches('}').count());
    }

    #[test]
    fn the_semicolon_copy_drops_the_last_statements_semicolon_before_the_member() {
        let (copy, line) = broken(SOURCE, Break::Semicolon, member()).unwrap();
        assert_eq!(line, 9);
        assert_eq!(copy.lines().nth(9), Some("        int y = 2"));
    }

    #[test]
    fn a_field_with_a_brace_in_its_string_is_no_method() {
        assert_eq!(
            first_method_close(SOURCE).map(|at| position_of(SOURCE, at)),
            Some(vlie_bench_harness::facts::schema::Pos(7, 4))
        );
        assert!(!is_method_header(" class B "));
        assert!(!is_method_header(" Runnable r = () -> "));
        assert!(is_method_header(" @Override public void run() throws X "));
    }

    #[test]
    fn a_missing_brace_passes_on_an_error_at_or_after_its_line() {
        let error = |line: u32| {
            json!([{"severity": 1, "range": {"start": {"line": line, "character": 0},
                "end": {"line": line, "character": 1}}}])
        };
        assert!(error_at_or_after(&error(12), 7));
        assert!(!error_at_or_after(&error(3), 7));
    }
}

mod concurrency {
    use super::session::{Fixture, Outcomes};
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};
    use vlie_bench_harness::{
        facts::{
            positions::{Expected, Site},
            schema::Pos,
        },
        lsp_client::Response,
        outcome::Outcome,
        servers::LaunchContext,
    };
    use vlie_bench_servers::servers::catalog;
    use vlie_bench_servers::servers::scenarios::stress::concurrency::{
        IN_FLIGHT, OLDER_GRACE, answered_older_text, before_indexed, collect_older_responses,
        early_requests, five_in_flight, identifier_end, interleave, record_storm, storm_calls,
        uncancelled,
    };

    #[test]
    fn an_identifier_ends_at_its_last_identifier_character() {
        let text = "a.\n  list.size();";
        assert_eq!(identifier_end(text, Pos(1, 7)), Pos(1, 11));
        assert_eq!(identifier_end(text, Pos(1, 11)), Pos(1, 11));
    }

    /// REQ-3946: an older completion is `stale` only when its items belong
    /// to a text older than the one current when it was sent, never for
    /// arriving after the newest.
    #[test]
    fn a_completion_is_stale_only_when_its_items_predate_its_request() {
        let list = |labels: &[&str]| {
            let items: Vec<Value> = labels.iter().map(|l| json!({"label": l})).collect();
            json!({"isIncomplete": false, "items": items})
        };
        let newest = list(&["getName", "getNumber"]);
        // Sent after `ge` was typed, answered from the text with only `g`.
        assert!(answered_older_text(
            &list(&["getName", "gzip"]),
            "ge",
            &newest,
            "getN"
        ));
        // Answered from the text it was sent for, or a newer one.
        assert!(!answered_older_text(
            &list(&["getName", "getAge"]),
            "ge",
            &newest,
            "getN"
        ));
        assert!(!answered_older_text(&newest, "ge", &newest, "getN"));
        // A server that lists every member whatever was typed shows nothing.
        let unfiltered = list(&["equals", "getName", "hashCode"]);
        assert!(!answered_older_text(&unfiltered, "ge", &unfiltered, "getN"));
    }

    /// A cancelled request may be answered with an error; one that failed on
    /// its own before the cancel has no time.
    #[test]
    fn an_error_before_the_cancel_is_an_error() {
        let now = Instant::now();
        let response = |result| Response {
            result,
            sent: now,
            first: now + Duration::from_millis(3),
            last: now + Duration::from_millis(3),
        };
        assert_eq!(
            uncancelled(&response(Err(json!({"code": -32603})))).0,
            Outcome::Error
        );
        let (outcome, took) = uncancelled(&response(Ok(json!([]))));
        assert_eq!((outcome, took), (Outcome::Passed, Some(0.003)));
    }

    /// REQ-3943: a fold that no construct of the file starts isn't an answer
    /// to time, and the folds of its bodies are.
    #[test]
    fn the_storm_judges_folding_ranges_by_the_files_folds() {
        let block = json!({"k": "block", "file": "A.java", "kind": "type",
            "range": [0, 8, 3, 1], "head": [0, 0]});
        let text = "class A {\n\n\n}\n";
        let outcomes = |start: u32| {
            let fixture = Fixture::new(&[("A.java", text)], std::slice::from_ref(&block));
            let offered = json!({"foldingRangeProvider": true});
            let answer = json!([{"startLine": start, "endLine": 2}]);
            let mut session = fixture.session(offered, move |_| Some(Ok(answer.clone())));
            let spec = catalog::find("M4").unwrap();
            let calls = storm_calls(&mut session, spec, 1);
            let call = calls.first().unwrap();
            let answer = session.request(call.method(), call.params().clone());
            record_storm(&mut session, spec, call, answer);
            session.outcomes("M4")
        };
        assert!(outcomes(0).contains(&Outcome::Passed));
        assert!(!outcomes(1).contains(&Outcome::Passed));
    }

    /// The older completions a server dropped share one wait after the
    /// newest, so four of them don't take four.
    #[test]
    fn the_older_completions_share_one_wait() {
        let text = "class A {\n    int n = b.getName();\n}\n";
        let fixture = Fixture::new(&[("A.java", text)], &[]);
        let mut session =
            fixture.unanswered(|n| (n == IN_FLIGHT).then(|| json!([{"label": "getName"}])));
        let site = Site {
            file: fixture.dir.path().join("A.java"),
            position: Pos(1, 14),
            expected: Expected::Label("getName".to_string()),
        };
        let spec = catalog::find("M2").unwrap();
        five_in_flight(&mut session, spec, &site, "getName", 1);
        assert_eq!(session.outcomes("M2"), [Outcome::Passed]);
        let now = std::cell::Cell::new(Instant::now());
        let mut waits = Vec::new();
        let older = collect_older_responses(
            &[1, 2, 3, 4],
            || now.get(),
            |id, remaining| {
                waits.push((id, remaining));
                now.set(now.get() + remaining);
                None::<Response>
            },
        );
        assert!(older.is_empty());
        assert_eq!(
            waits,
            [
                (1, OLDER_GRACE),
                (2, Duration::ZERO),
                (3, Duration::ZERO),
                (4, Duration::ZERO)
            ]
        );
    }

    /// REQ-4012: M3 runs in a session of its own, where nothing else gives
    /// it a row when the project has no member select to complete at.
    #[test]
    fn a_project_without_an_early_site_gives_m3_no_site() {
        let fixture = Fixture::new(&[], &[]);
        let ctx = LaunchContext {
            install: fixture.dir.path().to_path_buf(),
            jdk: None,
            heap: String::new(),
            collector: String::new(),
            state: fixture.dir.path().to_path_buf(),
            project: fixture.dir.path().to_path_buf(),
            port: None,
        };
        let log = fixture.dir.path().join("run0-cold.log");
        let started = before_indexed(&fixture.desc, &ctx, &fixture.facts, &log);
        assert_eq!(started.err(), Some(Outcome::NoSite));
    }

    /// REQ-3944: a server that exits before it registers a request didn't
    /// decline to offer it.
    #[test]
    fn a_crash_before_a_registration_is_a_crash_of_the_early_requests() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let site = |expected| Site {
            file: fixture.dir.path().join("A.java"),
            position: Pos(0, 0),
            expected,
        };
        let member = site(Expected::Label("x".to_string()));
        let file = site(Expected::Symbols(vec!["A".to_string()]));
        let mut dead = fixture.dead_session(json!({}));
        let crashed = (Outcome::Crashed, None);
        assert_eq!(
            early_requests(&mut dead, &member, &file),
            (crashed, crashed)
        );
        let mut broken = fixture.broken_session();
        let error = (Outcome::Error, None);
        assert_eq!(early_requests(&mut broken, &member, &file), (error, error));
    }

    #[test]
    fn interleaving_takes_one_of_each_list_in_turn() {
        assert_eq!(
            interleave(vec![vec![1, 2, 3], vec![10], vec![20, 21]]),
            vec![1, 10, 20, 2, 21, 3]
        );
    }
}

mod files {
    use super::session::registration;
    use super::session::{Fixture, Outcomes};
    use serde_json::json;
    use std::path::PathBuf;
    use vlie_bench_harness::outcome::Outcome;
    use vlie_bench_servers::servers::scenarios::stress::files::{
        created, discoverable, edited_files, package_line, run, same_path, unwatched_precondition,
    };

    /// REQ-3996: a server that registers a watcher although the client
    /// declared no watched-file registration waits for events Q5 withholds,
    /// so Q5 records `not offered` rather than a timeout; one that
    /// registers none is measured.
    #[test]
    fn a_watcher_registered_against_the_client_is_not_measured() {
        let watcher = [registration(
            "workspace/didChangeWatchedFiles",
            json!({"watchers": [{"globPattern": "**/*.java"}]}),
        )];
        assert_eq!(unwatched_precondition(&watcher), Some(Outcome::NotOffered));
        let other = [registration("textDocument/completion", json!({}))];
        assert_eq!(unwatched_precondition(&other), None);
        assert_eq!(unwatched_precondition(&[]), None);
    }

    /// REQ-3945: nothing is sent to a server that doesn't offer the request
    /// a figure is read from.
    #[test]
    fn a_file_change_nobody_can_ask_about_is_not_offered() {
        let source = ("A.java", "class A {}\n");
        let fixture = Fixture::new(&[source], &[]);
        let mut session = fixture.session(json!({}), |_| None);
        run(&mut session);
        for id in ["Q1", "Q2", "Q3", "Q4"] {
            assert_eq!(session.outcomes(id), [Outcome::NotOffered], "{id}");
        }
    }

    /// REQ-3944: a server that exits before it registers workspace symbol
    /// didn't decline to offer it.
    #[test]
    fn a_crash_before_a_registration_is_q5_s_outcome() {
        let fixture = Fixture::new(&[], &[]);
        let mut dead = fixture.dead_session(json!({}));
        assert_eq!(discoverable(&mut dead), Err(Outcome::Crashed));
        let mut broken = fixture.broken_session();
        assert_eq!(discoverable(&mut broken), Err(Outcome::Error));
    }

    /// REQ-4012: Q5 runs in a session of its own, where nothing else gives
    /// it a row when the project has no file to write beside.
    #[test]
    fn a_project_without_a_closed_source_gives_q5_no_site() {
        let fixture = Fixture::new(&[], &[]);
        let offered = json!({"workspaceSymbolProvider": true});
        let mut session = fixture.session(offered, |_| Some(Ok(json!([]))));
        created(&mut session, "Q5", false);
        assert_eq!(session.outcomes("Q5"), [Outcome::NoSite]);
    }

    #[test]
    fn a_package_line_is_taken_from_the_first_package_declaration() {
        assert_eq!(
            package_line("// x\npackage a.b ;\nclass A {}"),
            "package a.b;\n"
        );
        assert_eq!(package_line("class A {}"), "");
    }

    #[test]
    fn a_workspace_edit_names_its_files_in_either_form() {
        let changes = json!({"changes": {"file:///a/B.java": []}});
        assert_eq!(edited_files(&changes), vec![PathBuf::from("/a/B.java")]);
        let documents = json!({"documentChanges": [
            {"textDocument": {"uri": "file:///a/C.java", "version": 1}, "edits": []},
            {"kind": "rename", "oldUri": "file:///a/D.java", "newUri": "file:///a/E.java"}
        ]});
        assert_eq!(edited_files(&documents), vec![PathBuf::from("/a/C.java")]);
    }

    #[test]
    fn a_deleted_file_still_compares_by_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("Gone.java");
        let spelled = dir.path().join(".").join("Gone.java");
        assert!(same_path(&gone, &spelled));
        assert!(!same_path(&gone, &dir.path().join("Other.java")));
    }
}

mod soak {
    use vlie_bench_harness::{
        facts::schema::Pos,
        outcome::Outcome,
        soak::{COMPLETION_EVERY, EDITS, space_edit},
    };
    use vlie_bench_servers::servers::scenarios::stress::{
        offset,
        soak::{flat_memory_outcome, window_figure, window_of},
    };

    /// Applies one edit to `text`, as the server would.
    fn apply(text: &str, (start, end, insert): (Pos, Pos, &str)) -> String {
        let mut text = text.to_string();
        let range = offset(&text, start)..offset(&text, end);
        text.replace_range(range, insert);
        text
    }

    #[test]
    fn the_space_edits_return_the_text_to_its_original_every_second_edit() {
        let original = "class A {\n    void f() { a.size(); }\n}\n";
        let mut text = original.to_string();
        for n in 0..COMPLETION_EVERY {
            text = apply(&text, space_edit(n, 1));
            assert_eq!(text == original, n % 2 == 1, "after edit {n}");
        }
        assert_eq!(text, original);
    }

    #[test]
    fn edits_fall_in_ten_windows_of_five_hundred() {
        assert_eq!(window_of(0), 0);
        assert_eq!(window_of(499), 0);
        assert_eq!(window_of(500), 1);
        assert_eq!(window_of(EDITS - 1), 9);
        assert_eq!(window_figure(window_of(EDITS - 1)), "window 10");
    }

    #[test]
    fn memory_within_ten_percent_of_the_first_window_passes_req_4014() {
        let session = |last| [(0, 1_000), (5, 2_000), (9, last)];
        assert_eq!(flat_memory_outcome(&session(1_100)), Some(Outcome::Passed));
        assert_eq!(flat_memory_outcome(&session(900)), Some(Outcome::Passed));
        assert_eq!(flat_memory_outcome(&session(1_101)), Some(Outcome::Failed));
        assert_eq!(flat_memory_outcome(&[(0, 1_000)]), None);
    }
}
