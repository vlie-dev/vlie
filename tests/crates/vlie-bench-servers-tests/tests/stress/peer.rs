// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A scripted peer that sees every message a scenario sends and says what
//! it gets back, and the facts lines the scenarios read their sites from.

use parking_lot::Mutex;
use std::io::{BufReader, Write as _};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use vlie_bench_harness::lsp_client::file_uri;
use vlie_bench_harness_tests::lsp::{frame, memory_connected, read_frame};
use vlie_bench_servers::servers::Plan;
use vlie_bench_servers::servers::session::Session;
use vlie_bench_servers_tests::Fixture;

/// Every message the client sent, in order.
pub struct Seen(Arc<Mutex<Vec<Value>>>);

impl Seen {
    /// The messages of `method` the peer has read, once it has read all that
    /// was sent before this call.
    pub fn of(&self, session: &mut Session<'_>, method: &str) -> Vec<Value> {
        session.request("sync", Value::Null).unwrap();
        let seen = self.0.lock();
        seen.iter()
            .filter(|m| m["method"] == method)
            .cloned()
            .collect()
    }
}

/// A session with a peer that writes what `script` returns for each message,
/// and exits on `None`.
pub fn scripted<'a>(
    fixture: &'a Fixture,
    capabilities: Value,
    script: impl FnMut(&Value) -> Option<Vec<Value>> + Send + 'static,
) -> (Session<'a>, Seen) {
    scripted_until(fixture, capabilities, script, |_| false)
}

/// A scripted peer that can disconnect immediately after sending a reply.
pub fn scripted_until<'a>(
    fixture: &'a Fixture,
    capabilities: Value,
    mut script: impl FnMut(&Value) -> Option<Vec<Value>> + Send + 'static,
    close_after: impl Fn(&Value) -> bool + Send + 'static,
) -> (Session<'a>, Seen) {
    let (client, server_read, mut server) = memory_connected();
    let mut input = BufReader::new(server_read);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        while let Some(message) = read_frame(&mut input) {
            log.lock().push(message.clone());
            let replies = if message["method"] == "sync" {
                Some(vec![ok(&message, Value::Null)])
            } else {
                script(&message)
            };
            let Some(replies) = replies else { break };
            if replies.iter().any(|r| server.write_all(&frame(r)).is_err()) || close_after(&message)
            {
                break;
            }
        }
    });
    let project = fixture.dir.path().to_path_buf();
    let mut session = Session::over(client, &fixture.desc, &fixture.facts, project, "cold");
    session.capabilities = capabilities;
    (session, Seen(seen))
}

/// One round at one position.
pub fn one_position() -> Plan {
    Plan {
        rounds: 1,
        positions: 1,
        ..Plan::default()
    }
}

pub fn path(fixture: &Fixture, name: &str) -> PathBuf {
    fixture.dir.path().join(name)
}

pub fn uri(fixture: &Fixture, name: &str) -> String {
    file_uri(&path(fixture, name))
}

pub fn read(fixture: &Fixture, name: &str) -> String {
    std::fs::read_to_string(path(fixture, name)).unwrap()
}

pub fn ok(request: &Value, result: Value) -> Value {
    let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
    reply["result"] = result;
    reply
}

pub fn error(request: &Value, code: i64) -> Value {
    json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": code, "message": "no"}})
}

/// An error diagnostic on each of `lines`.
pub fn errors(lines: &[u32]) -> Value {
    lines
        .iter()
        .map(|line| {
            json!({"severity": 1, "range": {"start": {"line": line, "character": 0},
                "end": {"line": line, "character": 1}}})
        })
        .collect()
}

/// A full pull report with an error on each of `lines`.
pub fn report(lines: &[u32]) -> Value {
    json!({"kind": "full", "items": errors(lines)})
}

/// A push of errors on `lines` for `uri`, naming `version` where given.
pub fn publish(uri: &str, version: Option<i64>, lines: &[u32]) -> Value {
    let mut params = json!({"uri": uri, "diagnostics": errors(lines)});
    if let Some(version) = version {
        params["version"] = json!(version);
    }
    json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params})
}

/// The whole text a `didOpen` or a full `didChange` carries, with the URI
/// it belongs to.
pub fn whole_text(message: &Value) -> Option<(String, String)> {
    let params = &message["params"];
    let uri = params["textDocument"]["uri"].as_str()?;
    let text = params["textDocument"]["text"]
        .as_str()
        .or_else(|| params["contentChanges"][0]["text"].as_str())?;
    Some((uri.to_string(), text.to_string()))
}

pub fn scope(file: &str, line: u32, character: u32, local: &str) -> Value {
    json!({"k": "scope", "file": file, "pos": [line, character], "locals": [local],
        "fields": []})
}

pub fn select(file: &str, line: u32, character: u32, name: &str) -> Value {
    json!({"k": "select", "file": file, "pos": [line, character], "kind": "member",
        "receiver": "s", "receiver_kind": "local", "name": name,
        "name_range": [line, character, line, character], "members": []})
}

/// A declaration of `sym` whose name starts at `at`.
pub fn decl(file: &str, kind: &str, name: &str, sym: &str, at: (u32, u32)) -> Value {
    let end = at.1 + name.len() as u32;
    json!({"k": "decl", "file": file, "kind": kind, "name": name, "owner": "p",
        "sym": sym, "name_range": [at.0, at.1, at.0, end], "range": [at.0, 0, at.0, end],
        "access": "public", "static": false, "top": kind == "class"})
}

/// A use in `file` at `at` of the symbol `sym` declared in `target`.
pub fn reference(file: &str, at: (u32, u32), name: &str, sym: &str, target: &str) -> Value {
    let end = at.1 + name.len() as u32;
    json!({"k": "ref", "file": file, "range": [at.0, at.1, at.0, end], "name": name,
        "sym": sym, "target_kind": "class", "origin": "source", "target_file": target,
        "class": sym, "qualified": false, "ctx": "other"})
}

/// A single-type import of `sym` whose name starts at `at`.
pub fn import(file: &str, at: (u32, u32), sym: &str) -> Value {
    let end = at.1 + sym.len() as u32;
    json!({"k": "import", "file": file, "name": sym, "static": false,
        "range": [at.0, at.1, at.0, end], "sym": sym})
}

/// A call in `file` at `at` of the method `sym` declared in `target`.
pub fn call(file: &str, at: (u32, u32), sym: &str, target: &str) -> Value {
    json!({"k": "call", "file": file, "range": [at.0, at.1, at.0, at.1 + 1],
        "callee": sym, "callee_kind": "method", "callee_file": target, "name": "f",
        "ctx": "call", "args": [], "overloads": 1})
}
