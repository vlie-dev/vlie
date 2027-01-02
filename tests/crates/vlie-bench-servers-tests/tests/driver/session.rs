// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::{Client, Exit, ServerProcess, file_uri};
use vlie_bench_harness::{judge::failure, outcome::Outcome, record::Unit};
use vlie_bench_servers::servers::record::ScenarioResult;
use vlie_bench_servers::servers::session::{Progress, Session, client_capabilities};
use vlie_bench_servers_tests::{Fixture, Outcomes, registration};

/// The methods and URIs the fake server saw, in order.
type Seen = Arc<Mutex<Vec<Value>>>;

/// A session whose server records every message and answers each request
/// with `null`.
fn recording(fixture: &Fixture) -> (Session<'_>, Seen) {
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    let session = fixture.scripted(json!({}), move |message| {
        log.lock().push(message.clone());
        if message.get("id").is_some() {
            vec![json!({"jsonrpc": "2.0", "id": message["id"], "result": null})]
        } else {
            Vec::new()
        }
    });
    (session, seen)
}

/// The messages of `method` the server has seen once it has answered one
/// more request, which it reads after them.
fn sent(session: &mut Session<'_>, seen: &Seen, method: &str) -> Vec<Value> {
    session.request("ping", Value::Null).unwrap();
    let seen = seen.lock();
    seen.iter()
        .filter(|m| m["method"] == method)
        .cloned()
        .collect()
}

fn result<'r>(results: &'r [ScenarioResult], id: &str) -> &'r ScenarioResult {
    results.iter().find(|r| r.id == id).unwrap()
}

#[test]
fn a_file_is_opened_once_with_its_text() {
    let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
    let path = fixture.dir.path().join("A.java");
    let (mut session, seen) = recording(&fixture);
    let uri = session.open(&path).unwrap();
    assert_eq!(uri, file_uri(&path));
    assert_eq!(session.open(&path).unwrap(), uri);
    let opened = sent(&mut session, &seen, "textDocument/didOpen");
    assert_eq!(opened.len(), 1, "{opened:?}");
    assert_eq!(
        opened[0]["params"]["textDocument"],
        json!({"uri": uri, "languageId": "java", "version": 1, "text": "class A {}\n"})
    );
}

#[test]
fn a_file_that_cannot_be_read_is_not_opened() {
    let fixture = Fixture::new(&[], &[]);
    let (mut session, seen) = recording(&fixture);
    let missing = fixture.dir.path().join("Missing.java");
    let error = session.open(&missing).unwrap_err().to_string();
    assert!(error.contains("Missing.java"), "{error}");
    assert!(sent(&mut session, &seen, "textDocument/didOpen").is_empty());
}

#[test]
fn a_request_returns_the_servers_result_or_error() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.session(json!({}), |request| {
        Some(match request["method"].as_str() {
            Some("yes") => Ok(json!(1)),
            _ => Err(json!({"code": -32601})),
        })
    });
    let yes = session.request("yes", Value::Null).unwrap();
    assert_eq!(yes.result, Ok(json!(1)));
    let no = session.request("no", Value::Null).unwrap();
    assert_eq!(no.result, Err(json!({"code": -32601})));
}

/// REQ-3990: a registration that arrives with an answer is read from the
/// session's messages.
#[test]
fn a_sessions_options_include_what_the_server_registered_since() {
    let fixture = Fixture::new(&[], &[]);
    let mut session = fixture.scripted(json!({"hoverProvider": true}), |message| {
        vec![
            registration("textDocument/completion", json!({"resolveProvider": true})).value,
            json!({"jsonrpc": "2.0", "id": message["id"], "result": null}),
        ]
    });
    assert_eq!(session.provider_options("completionProvider"), Value::Null);
    session.request("ping", Value::Null).unwrap();
    let options = session.provider_options("completionProvider");
    assert_eq!(options, json!({"resolveProvider": true}));
    assert_eq!(session.provider_options("hoverProvider"), json!({}));
    assert_eq!(session.provider_options("renameProvider"), Value::Null);
}

#[test]
fn a_session_before_its_handshake_has_nothing_recorded_or_offered() {
    let fixture = Fixture::new(&[], &[]);
    let (client, _server_read, _server_write) = vlie_bench_harness_tests::lsp::memory_connected();
    let project = fixture.dir.path().to_path_buf();
    let before = Instant::now();
    let session = Session::over(client, &fixture.desc, &fixture.facts, project, "warm");
    assert_eq!(session.capabilities, Value::Null);
    assert_eq!(session.state, "warm");
    assert_eq!(session.spawned, session.initialized);
    assert!(session.spawned >= before);
    assert_eq!(session.project, fixture.dir.path());
    assert!(session.results().is_empty());
}

/// A server process that has exited as soon as it is asked.
struct Exited(Instant, Arc<vlie_test_mocks::ManualEventClock>);

impl ServerProcess for Exited {
    fn id(&self) -> u32 {
        // No process has this number, so nothing is sampled.
        u32::MAX
    }

    fn started(&self) -> Instant {
        self.0
    }

    fn exit(&mut self) -> std::io::Result<Option<Exit>> {
        self.1.advance(Duration::from_secs(2));
        Ok(Some(Exit {
            success: true,
            status: "exit status: 0".to_string(),
        }))
    }
}

fn over_process(fixture: &Fixture, client: Client) -> Session<'_> {
    let project = fixture.dir.path().to_path_buf();
    Session::over(client, &fixture.desc, &fixture.facts, project, "warm")
}

/// A6: the time from `shutdown` to the process's exit, after `exit` was
/// sent; the session counts from the process's start.
#[test]
fn a_server_that_answers_shutdown_and_exits_has_its_time() {
    let fixture = Fixture::new(&[], &[]);
    let started = Instant::now();
    let clock = Arc::new(vlie_test_mocks::ManualEventClock::new(
        started + Duration::from_secs(5),
    ));
    let (client_read, mut server) = vlie_test_mocks::channel_pipe();
    let (server_read, client_write) = vlie_test_mocks::channel_pipe();
    let client = Client::over_with_clock(
        client_read,
        client_write,
        Box::new(|_| Value::Null),
        clock.clone(),
    );
    let mut input = std::io::BufReader::new(server_read);
    let seen = Seen::default();
    let log = Arc::clone(&seen);
    let reader = std::thread::spawn(move || {
        while let Some(message) = vlie_bench_harness_tests::lsp::read_frame(&mut input) {
            if message.get("id").is_some() {
                let reply = json!({"id": message["id"], "result": null});
                let frame = vlie_bench_harness_tests::lsp::frame(&reply);
                std::io::Write::write_all(&mut server, &frame).unwrap();
            }
            let last = message["method"] == "exit";
            log.lock().push(message["method"].clone());
            if last {
                break;
            }
        }
    });
    let session = over_process(&fixture, client.with_server(Exited(started, clock)));
    assert_eq!(session.spawned, started);
    let results = session.finish();
    reader.join().unwrap();
    assert_eq!(*seen.lock(), [json!("shutdown"), json!("exit")]);
    let shutdown = result(&results, "A6");
    assert_eq!(shutdown.figure, "shutdown to exit (warm)");
    assert_eq!(
        (shutdown.start.as_str(), shutdown.stop.as_str()),
        ("shutdown first byte", "process exit")
    );
    assert_eq!(shutdown.outcomes.count(Outcome::Passed), 1, "{shutdown:?}");
    assert_eq!(shutdown.runs[0], [2.0], "{shutdown:?}");
}

#[test]
fn a_refused_shutdown_is_an_error() {
    let fixture = Fixture::new(&[], &[]);
    let session = fixture.session(json!({}), |_| Some(Err(json!({"code": 1}))));
    let results = session.finish();
    let shutdown = result(&results, "A6");
    assert_eq!(shutdown.outcomes.count(Outcome::Error), 1, "{shutdown:?}");
    assert!(shutdown.runs[0].is_empty());
}

/// A6: a server that crashed before the shutdown didn't answer it late.
#[test]
fn a_crashed_server_has_no_shutdown_time() {
    let fixture = Fixture::new(&[], &[]);
    let session = fixture.dead_session(json!({}));
    let results = session.finish();
    let shutdown = result(&results, "A6");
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
            let result = result(&results, id);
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

#[test]
fn memory_readings_of_one_figure_share_a_row_named_with_the_state() {
    let fixture = Fixture::new(&[], &[]);
    let (mut session, _) = recording(&fixture);
    session.record_memory("N3", "resident memory", Some(5));
    session.record_memory("N3", "resident memory", Some(7));
    session.record_memory("N3", "another", Some(9));
    let rows: Vec<(&str, &[f64])> = session
        .results()
        .iter()
        .map(|r| (r.figure.as_str(), r.runs[0].as_slice()))
        .collect();
    assert_eq!(
        rows,
        [
            ("resident memory (cold)", &[5.0, 7.0] as &[f64]),
            ("another (cold)", &[9.0]),
        ]
    );
    let first = &session.results()[0];
    assert_eq!(first.unit, Unit::Bytes);
    assert_eq!(first.outcomes.count(Outcome::Passed), 2);
    assert_eq!(
        (first.start.as_str(), first.stop.as_str()),
        ("last didClose", "memory settled")
    );
}

/// REQ-3968: every open document is closed before memory is read, and a
/// session with nothing sampling it doesn't wait for a reading.
#[test]
fn settling_closes_every_open_document() {
    let fixture = Fixture::new(
        &[("A.java", "class A {}\n"), ("B.java", "class B {}\n")],
        &[],
    );
    let (mut session, seen) = recording(&fixture);
    let a = session.open(&fixture.dir.path().join("A.java")).unwrap();
    let b = session.open(&fixture.dir.path().join("B.java")).unwrap();
    session.close_all_and_settle();
    assert!(session.client.open_documents().is_empty());
    let closed: Vec<Value> = sent(&mut session, &seen, "textDocument/didClose")
        .iter()
        .map(|m| m["params"]["textDocument"]["uri"].clone())
        .collect();
    assert_eq!(closed, [json!(a), json!(b)]);
    assert_eq!(session.outcomes("N3"), [Outcome::Failed]);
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
        json!({"event": "sample", "id": "B3", "server": "overwritten"}),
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

/// A log outside a `<server>-<project>` directory, or whose directory takes
/// no file, writes no progress, and the run goes on.
#[test]
fn a_log_outside_the_servers_directory_writes_no_progress() {
    let dir = tempfile::tempdir().unwrap();
    for (log, server) in [
        ("priming.log", "vlie"),
        ("vlie/logs/run0.log", "vlie"),
        ("vlie-x-guava/logs/run0.log", "vli"),
        ("jdtls-guava/logs/run0.log", "vlie"),
        // The directory doesn't exist, so the file can't be made.
        ("vlie-guava/logs/run0.log", "vlie"),
    ] {
        let found = Progress::open(&dir.path().join(log), server);
        assert!(found.is_none(), "{log} for {server}");
    }
    assert!(Progress::open(std::path::Path::new("run0.log"), "vlie").is_none());
    assert!(Progress::open(std::path::Path::new("/"), "vlie").is_none());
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
