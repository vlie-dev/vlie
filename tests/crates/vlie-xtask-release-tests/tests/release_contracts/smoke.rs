// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use serde_json::{Map, Value, json};
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
use vlie_xtask_release::release::{server::Transport, smoke::*};

use super::ports::{ScriptedCommands, output};

const JAVA: &str = r#"{"file":"JavaSmoke.java","code":"J08001","severity":"error"}"#;
const KOTLIN: &str = r#"{"file":"KotlinSmoke.kt","code":"K08001","severity":"error"}"#;

#[test]
fn smoke_cli_requires_exact_java_and_kotlin_errors_and_an_isolated_daemon() {
    let stdout =
        format!("{KOTLIN}\n{{\"skipped_extensions\":[]}}\n{{\"severity\":\"warning\"}}\n{JAVA}\n");
    let mut io = ScriptedCommands::new([output(1, stdout, "")]);
    check_project_with(
        &mut io,
        Path::new("candidate"),
        Path::new("project"),
        Path::new("daemon"),
    )
    .unwrap();
    let call = &io.calls()[0];
    assert_eq!(
        call.args,
        [
            "check",
            "--no-sync",
            "--format",
            "json",
            "--limit",
            "0",
            "project"
        ]
    );
    assert_eq!(call.program, "candidate");
    assert_eq!(call.directory.as_deref(), Some(Path::new("project")));
    assert_eq!(call.timeout, Some(Duration::from_secs(60)));
    for key in [
        "VLIE_NO_DAEMON",
        "VLIE_DAEMON_ENABLED",
        "VLIE_DAEMON_ADDRESS",
        "VLIE_DAEMON_ADDR",
    ] {
        assert_eq!(call.environment.get(OsStr::new(key)), Some(&None));
    }
    assert_eq!(
        call.environment[OsStr::new("VLIE_DAEMON_DIR")].as_deref(),
        Some(OsStr::new("daemon"))
    );
    assert_eq!(
        call.environment[OsStr::new("VLIE_DAEMON_IDLE_TIMEOUT_SECS")].as_deref(),
        Some(OsStr::new("0"))
    );
}

#[test]
fn smoke_cli_rejects_bad_exit_and_malformed_missing_or_extra_diagnostics() {
    for (status, stdout, message) in [
        (2, format!("{JAVA}\n{KOTLIN}"), "check exited 2, expected 1"),
        (1, "not-json".into(), "parsing check diagnostic JSON"),
        (1, "[]".into(), "expected JSON object"),
        (1, "{}".into(), "diagnostic missing severity"),
        (
            1,
            r#"{"severity":"error"}"#.into(),
            "diagnostic missing file",
        ),
        (
            1,
            r#"{"severity":"error","file":"JavaSmoke.java"}"#.into(),
            "diagnostic missing code",
        ),
        (1, JAVA.into(), "check returned"),
        (1, format!("{JAVA}\n{KOTLIN}\n{JAVA}"), "check returned"),
    ] {
        let mut io = ScriptedCommands::new([output(status, stdout, "")]);
        let error = check_project_with(
            &mut io,
            Path::new("candidate"),
            Path::new("project"),
            Path::new("daemon"),
        )
        .unwrap_err();
        assert!(error.to_string().contains(message), "{error:#}");
    }
    let mut io = ScriptedCommands::new([output(1, [0xff], "")]);
    assert!(
        check_project_with(
            &mut io,
            Path::new("candidate"),
            Path::new("project"),
            Path::new("daemon")
        )
        .unwrap_err()
        .to_string()
        .contains("decoding check stdout")
    );
}

struct Lsp {
    receive: ScriptedCalls<(String, Instant), Result<Value>>,
    sent: Vec<Value>,
}

impl Lsp {
    fn new(replies: impl IntoIterator<Item = Result<Value>>) -> Self {
        Self {
            receive: ScriptedCalls::new(replies),
            sent: Vec::new(),
        }
    }

    fn run(&mut self, status: u8) -> Result<()> {
        let project = if cfg!(windows) {
            Path::new(r"C:\project")
        } else {
            Path::new("/project")
        };
        check_lsp_with(
            self,
            project,
            Instant::now() + Duration::from_secs(60),
            || Ok(exit_status(status)),
        )
    }
}

impl Transport for Lsp {
    fn send(&mut self, message: Map<String, Value>) -> Result<()> {
        self.sent.push(Value::Object(message));
        Ok(())
    }

    fn receive(&mut self, awaited: &str, deadline: Instant) -> Result<Map<String, Value>> {
        let value = self.receive.call((awaited.into(), deadline)).unwrap()?;
        Ok(value.as_object().unwrap().clone())
    }
}

fn reply(id: u64, result: Value) -> Result<Value> {
    let mut reply = json!({"jsonrpc":"2.0","id":id});
    reply["result"] = result;
    Ok(reply)
}
fn error(id: u64, code: i64) -> Result<Value> {
    Ok(json!({"jsonrpc":"2.0","id":id,"error":{"code":code}}))
}
fn initialized() -> Result<Value> {
    reply(1, json!({"capabilities":{"diagnosticProvider":{}}}))
}
fn indexing() -> Result<Value> {
    Ok(json!({"jsonrpc":"2.0","method":"$/logTrace","params":{"message":"indexed 2 files"}}))
}
fn diagnostic(code: &str) -> Value {
    json!({"kind":"full","items":[{"severity":1,"code":code},{"severity":2,"code":"W"}]})
}

#[test]
fn smoke_lsp_requires_indexing_and_full_diagnostics_then_exit_with_fresh_retry_ids() {
    let mut io = Lsp::new([
        initialized(),
        Ok(json!({"jsonrpc":"2.0","method":"other"})),
        indexing(),
        error(2, -32802),
        reply(3, diagnostic("J08001")),
        reply(4, diagnostic("K08001")),
        reply(5, Value::Null),
    ]);
    io.run(0).unwrap();
    let methods: Vec<_> = io
        .sent
        .iter()
        .map(|message| message["method"].as_str().unwrap())
        .collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "initialized",
            "textDocument/didOpen",
            "textDocument/diagnostic",
            "textDocument/diagnostic",
            "textDocument/didOpen",
            "textDocument/diagnostic",
            "shutdown",
            "exit"
        ]
    );
    let ids: Vec<_> = io
        .sent
        .iter()
        .filter_map(|message| message["id"].as_u64())
        .collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(
        io.sent[0]["params"]["initializationOptions"]["trusted"],
        false
    );
    assert_eq!(io.sent[2]["params"]["textDocument"]["languageId"], "java");
    assert_eq!(io.sent[5]["params"]["textDocument"]["languageId"], "kotlin");
    for index in [2, 5] {
        assert!(
            !io.sent[index]["params"]["textDocument"]["text"]
                .as_str()
                .unwrap()
                .is_empty()
        );
    }
    let receives = io.receive.calls();
    assert!(
        receives
            .iter()
            .all(|(_, deadline)| *deadline == receives[0].1)
    );
}

#[test]
fn smoke_lsp_rejects_invalid_initialization_indexing_and_response_envelopes() {
    for (frames, reason) in [
        (vec![reply(1, json!({}))], "missing diagnostic provider"),
        (vec![Ok(json!({"id":1,"result":null}))], "invalid JSON-RPC"),
        (vec![reply(2, json!({}))], "unexpected response"),
        (vec![error(1, -32802)], "unexpected response"),
        (
            vec![Ok(json!({"jsonrpc":"2.0","id":1,"result":{},"error":{}}))],
            "unexpected response",
        ),
        (
            vec![initialized(), reply(2, Value::Null)],
            "workspace indexing: unexpected message",
        ),
        (
            vec![Err(anyhow!("initialize: server closed stdout"))],
            "server closed stdout",
        ),
    ] {
        let mut io = Lsp::new(frames);
        assert!(io.run(0).unwrap_err().to_string().contains(reason));
    }
}

#[test]
fn smoke_lsp_rejects_bad_diagnostics_bounded_cancellation_shutdown_and_exit() {
    for bad in [
        json!({"kind":"unchanged","items":[]}),
        json!({"kind":"full","items":[{"severity":1}]}),
        json!({"kind":"full","items":[{"severity":1,"code":3}]}),
        diagnostic("other"),
        json!({"kind":"full","items":[{"severity":1,"code":"J08001"},{"severity":1,"code":"J08001"}]}),
    ] {
        let mut io = Lsp::new([initialized(), indexing(), reply(2, bad)]);
        assert!(
            io.run(0)
                .unwrap_err()
                .to_string()
                .contains("diagnostic pull for JavaSmoke.java")
        );
    }
    let mut io = Lsp::new([initialized(), indexing(), error(2, -32603)]);
    assert!(
        io.run(0)
            .unwrap_err()
            .to_string()
            .contains("unexpected response")
    );
    let mut io = Lsp::new(
        [initialized(), indexing()]
            .into_iter()
            .chain((2..7).map(|id| error(id, -32802))),
    );
    assert!(
        io.run(0)
            .unwrap_err()
            .to_string()
            .contains("cancelled all 5 attempts")
    );
    for (shutdown, status, reason) in [
        (json!({}), 0, "expected a null result"),
        (Value::Null, 3, "lsp exited 3, expected 0"),
    ] {
        let mut io = Lsp::new([
            initialized(),
            indexing(),
            reply(2, diagnostic("J08001")),
            reply(3, diagnostic("K08001")),
            reply(4, shutdown),
        ]);
        assert!(io.run(status).unwrap_err().to_string().contains(reason));
    }
}

#[test]
fn smoke_daemon_requires_one_of_each_call_and_balanced_lifetime_before_deadline() {
    let running = "d started now\nd runs a command call\nd runs a lsp call\n";
    let stopped = format!("{running}d stopped, done");
    let mut logs = ScriptedCalls::new([running.to_owned(), stopped]);
    let mut pauses = 0;
    check_daemon_with(
        || logs.call(()).unwrap(),
        || {
            pauses += 1;
            true
        },
    )
    .unwrap();
    assert_eq!(pauses, 1);
    for (log, reason) in [
        ("d runs a lsp call", "'command': 0, 'lsp': 1"),
        ("d runs a command call", "'command': 1, 'lsp': 0"),
        (
            "d runs a command call\nd runs a lsp call",
            "logged no start",
        ),
        (running, "still runs"),
    ] {
        assert!(
            check_daemon_with(|| log.to_owned(), || false)
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
    }
    assert!(
        check_daemon_with(
            || format!("{running}d stopped, done\nd stopped, done"),
            || false
        )
        .unwrap_err()
        .to_string()
        .contains("more stops")
    );
}

#[test]
fn smoke_daemon_reads_log_files_in_path_order_and_skips_unreadable_files() {
    let mut fs = MemoryFileSystem::default();
    fs.put_file("daemon/vlie/b.log", "b");
    fs.put_file("daemon/vlie/a.log", "a");
    fs.put_file("daemon/vlie/unreadable.log", "hidden");
    fs.set_failure(
        FileOperation::Read,
        "daemon/vlie/unreadable.log",
        std::io::ErrorKind::PermissionDenied,
    );
    fs.put_file("daemon/vlie/c.txt", "irrelevant");
    assert_eq!(daemon_log(&fs, Path::new("daemon")), "ab");
    assert!(daemon_log(&fs, Path::new("missing")).is_empty());
}
