// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a server does while its client sends but doesn't read, over the pipes
//! of a direct session and of one the daemon serves.

use std::collections::BTreeMap;
use std::process::ChildStdin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;

use super::*;

/// How much each request carries, and its answer returns.
const SIZE: usize = 64 * 1024;

/// How many answers are more than the queue of a direct session holds, yet
/// leave it and the daemon's bridge room to read on.
const BLOCKING: usize = 270;

/// How many requests are more than everything between the client and the
/// server holds.
const FLOOD: usize = 1200;

/// How long nothing moves before the server counts as one that has stopped
/// reading.
const STILL: Duration = Duration::from_secs(2);

/// A `vlie lsp` whose output is read only when the test says so.
struct SlowClient {
    child: Child,
    stdin: ChildStdin,
    stdout: Box<dyn BufRead + Send>,
}

impl SlowClient {
    /// Starts a server and initializes it on `workspace`.
    fn start(mut vlie: Command, workspace: &std::path::Path, capabilities: &Value) -> Self {
        let mut child = vlie
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("vlie lsp starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = Box::new(BufReader::new(child.stdout.take().unwrap()));
        let mut client = Self {
            child,
            stdin,
            stdout,
        };
        client.send(&json!({
            "jsonrpc": "2.0", "id": "start", "method": "initialize",
            "params": {
                "processId": null, "rootUri": file_uri(workspace), "capabilities": capabilities
            }
        }));
        client.receive_until(|message| message["id"] == "start");
        client.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        client
    }

    fn send(&mut self, message: &Value) {
        send(&mut self.stdin, message);
    }

    /// Reads until a message `matches`, and returns it.
    fn receive_until(&mut self, mut matches: impl FnMut(&Value) -> bool) -> Value {
        loop {
            let message = read_message(&mut self.stdout).unwrap().expect("a message");
            if matches(&message) {
                return message;
            }
        }
    }

    /// The error code of each answer, until all of `ids` have one.
    fn answers(&mut self, ids: usize) -> BTreeMap<String, Vec<Value>> {
        let mut answers = BTreeMap::<_, Vec<_>>::new();
        while answers.len() < ids {
            let answer = self.receive_until(|message| message["method"].is_null());
            answers
                .entry(answer["id"].to_string())
                .or_default()
                .push(answer["error"]["code"].clone());
        }
        answers
    }

    /// The names of the fields in the server's text of `uri`.
    fn fields(&mut self, uri: &str) -> Vec<String> {
        let mut names = Vec::new();
        // The server has no symbols before it has indexed the workspace.
        crate::daemon::eventually("the symbols are answered", || {
            self.send(&json!({
                "jsonrpc": "2.0", "id": "symbols", "method": "textDocument/documentSymbol",
                "params": {"textDocument": {"uri": uri}}
            }));
            let answer = self.receive_until(|message| message["id"] == "symbols");
            if !answer["result"].is_array() {
                return false;
            }
            names = fields(&answer);
            true
        });
        names
    }

    /// The answer to a last request after the flood, and a regular end.
    fn end_well(mut self) {
        self.send(&json!({"jsonrpc": "2.0", "id": "end", "method": "shutdown"}));
        // No request is answered twice.
        let last = self.receive_until(|message| message["method"].is_null());
        assert_eq!(last["id"], "end");
        self.send(&json!({"jsonrpc": "2.0", "method": "exit"}));
        let mut child = self.child;
        let status = wait_within(&mut child, EXIT_BOUND, "the server still runs after exit,");
        assert_eq!(status.code(), Some(0));
    }
}

fn send(stdin: &mut ChildStdin, message: &Value) {
    let body = message.to_string();
    write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    stdin.flush().unwrap();
}

/// A request that is answered with what it carries: a client that declares no
/// lens resolution gets a lens back as it is.
fn echo(id: usize) -> Value {
    let zero = json!({"line": 0, "character": 0});
    json!({
        "jsonrpc": "2.0", "id": id, "method": "codeLens/resolve",
        "params": {"range": {"start": zero, "end": zero}, "data": "x".repeat(SIZE)}
    })
}

/// Sends `messages` on a thread, and counts those the server took.
fn flood(
    mut stdin: ChildStdin,
    messages: impl Iterator<Item = Value> + Send + 'static,
) -> (Arc<AtomicUsize>, JoinHandle<ChildStdin>) {
    let taken = Arc::new(AtomicUsize::new(0));
    let count = taken.clone();
    let sending = std::thread::spawn(move || {
        for message in messages {
            send(&mut stdin, &message);
            count.fetch_add(1, Ordering::SeqCst);
        }
        stdin
    });
    (taken, sending)
}

/// How many messages the server took by the time it takes no more.
fn settled(taken: &AtomicUsize) -> usize {
    let deadline = Instant::now() + SESSION_BOUND;
    let mut last = (taken.load(Ordering::SeqCst), Instant::now());
    while last.1.elapsed() < STILL {
        assert!(Instant::now() < deadline, "the server reads on: {}", last.0);
        std::thread::sleep(Duration::from_millis(20));
        let now = taken.load(Ordering::SeqCst);
        if now != last.0 {
            last = (now, Instant::now());
        }
    }
    last.0
}

/// REQ-9812: a server whose client doesn't read stops reading too, so what it
/// holds is bounded. Once the client reads, each request has its answer.
#[test]
fn a_client_that_does_not_read_is_not_read_either() {
    with_and_without_daemon(|vlie, _| {
        let workspace = workspace();
        let SlowClient {
            child,
            stdin,
            stdout,
        } = SlowClient::start(vlie(), workspace.path(), &json!({}));
        let (taken, sending) = flood(stdin, (0..FLOOD).map(echo));
        let taken = settled(&taken);
        assert!(taken < FLOOD, "the server took all {taken} requests");
        // The writer goes on as the reader makes room.
        let reading = std::thread::spawn(move || {
            let mut answers = BTreeMap::<_, usize>::new();
            let mut stdout = stdout;
            while answers.len() < FLOOD {
                let message = read_message(&mut stdout).unwrap().expect("a message");
                if message["method"].is_null() {
                    let echoed = message["result"]["data"].as_str().map(str::len);
                    assert_eq!(echoed, Some(SIZE), "{:.200}", message.to_string());
                    *answers.entry(message["id"].to_string()).or_default() += 1;
                }
            }
            (answers, stdout)
        });
        let stdin = sending.join().unwrap();
        let (answers, stdout) = reading.join().unwrap();
        assert!(answers.values().all(|count| *count == 1));
        SlowClient {
            child,
            stdin,
            stdout,
        }
        .end_well();
    });
}

/// REQ-1299, REQ-9812: a cancellation reaches a request behind output that
/// the client doesn't read, and the changes of a document keep their order.
#[test]
fn cancellation_and_changes_pass_output_that_is_not_read() {
    const EVERY: usize = 10;
    with_and_without_daemon(|vlie, served_by| {
        let workspace = workspace();
        let progress = json!({"window": {"workDoneProgress": true}});
        let mut client = SlowClient::start(vlie(), workspace.path(), &progress);
        let uri = file_uri(&workspace.path().join("A.java"));
        // References wait for the index, which starts once its progress has a token.
        let token =
            client.receive_until(|message| message["method"] == "window/workDoneProgress/create");
        client.send(&json!({
            "jsonrpc": "2.0", "id": "held", "method": "textDocument/references",
            "params": {
                "textDocument": {"uri": uri}, "position": {"line": 0, "character": 6},
                "context": {"includeDeclaration": true}
            }
        }));
        client.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": uri, "languageId": "java", "version": 1, "text": "class A {\n"
            }}
        }));
        for id in 0..BLOCKING {
            client.send(&echo(id));
            if id % EVERY == 0 {
                // Each inserts a line behind the one before.
                let line = id / EVERY + 1;
                let end = json!({"line": line, "character": 0});
                client.send(&json!({
                    "jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": {
                        "textDocument": {"uri": uri, "version": line + 1},
                        "contentChanges": [{
                            "range": {"start": end, "end": end}, "text": format!("int f{line};\n")
                        }]
                    }
                }));
            }
        }
        client.send(&echo(BLOCKING));
        for id in [json!("held"), json!(BLOCKING)] {
            client.send(&json!({
                "jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": id}
            }));
        }
        std::thread::sleep(STILL);
        let answers = client.answers(BLOCKING + 2);
        for (id, codes) in &answers {
            let [code] = &codes[..] else {
                panic!("{id}: {codes:?}");
            };
            if *id == BLOCKING.to_string() {
                // The queue of a direct session is full, so this request still waits. The bridge
                // of the daemon takes the answers in, so there it may have run.
                let ran = matches!(served_by, Server::Daemon) && code.is_null();
                assert!(ran || *code == -32800, "{id}: {code}");
            } else {
                let held = id == "\"held\"";
                let expected = if held { json!(-32800) } else { Value::Null };
                assert_eq!(*code, expected, "{id}");
            }
        }
        client.send(&json!({"jsonrpc": "2.0", "id": token["id"], "result": null}));
        assert_eq!(
            client.fields(&uri),
            expected_fields(BLOCKING.div_ceil(EVERY))
        );
        client.end_well();
    });
}

/// The names of the fields in a flat or nested `documentSymbol` answer.
fn fields(answer: &Value) -> Vec<String> {
    fn collect(symbols: &Value, names: &mut Vec<String>) {
        for symbol in symbols.as_array().into_iter().flatten() {
            let name = symbol["name"].as_str().unwrap();
            if name.starts_with('f') {
                names.push(name.split([' ', ':']).next().unwrap().to_owned());
            }
            collect(&symbol["children"], names);
        }
    }
    let mut names = Vec::new();
    collect(&answer["result"], &mut names);
    assert!(!names.is_empty(), "{answer}");
    names
}

fn expected_fields(count: usize) -> Vec<String> {
    (1..=count).map(|line| format!("f{line}")).collect()
}

/// REQ-0767, REQ-9812: a daemon lost while the editor doesn't read leaves
/// each request with one answer, first those that waited for the editor, and
/// the session goes on with the latest text.
#[test]
fn a_daemon_lost_behind_unread_output_leaves_a_known_state() {
    let home = Home::new();
    let workspace = workspace();
    let mut client = SlowClient::start(home.vlie(), workspace.path(), &json!({}));
    let uri = file_uri(&workspace.path().join("A.java"));
    client.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {
            "uri": uri, "languageId": "java", "version": 1, "text": "class A {\n"
        }}
    }));
    client.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": {
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": "class A {\nint f1;\nint f2;\n"}]
        }
    }));
    let SlowClient {
        child,
        stdin,
        stdout,
    } = client;
    // The input stops once output has filled everything on its way to the editor.
    let (taken, sending) = flood(stdin, (0..FLOOD).map(echo));
    let taken = settled(&taken);
    assert!(taken < FLOOD, "the server took all {taken} requests");
    let pid = home.only_daemon();
    crate::daemon::process::kill(pid);
    crate::daemon::eventually("the killed daemon exits", || {
        !crate::daemon::process::is_running(pid)
    });
    let reading = std::thread::spawn(move || {
        let mut answers = BTreeMap::<_, Vec<_>>::new();
        let mut before_loss = None;
        let mut stdout = stdout;
        while answers.len() < FLOOD {
            let message = read_message(&mut stdout).unwrap().expect("a message");
            if message["method"].is_null() {
                let code = message["error"]["code"].clone();
                assert!(
                    code.is_null() || code == -32801,
                    "{:.200}",
                    message.to_string()
                );
                if !code.is_null() {
                    before_loss.get_or_insert(answers.len());
                }
                let codes = answers.entry(message["id"].to_string()).or_default();
                codes.push(code);
            }
        }
        (answers, before_loss, stdout)
    });
    let stdin = sending.join().unwrap();
    let (answers, before_loss, stdout) = reading.join().unwrap();
    assert!(answers.values().all(|codes| codes.len() == 1));
    let before_loss = before_loss.expect("some requests were lost with the daemon");
    // The bridge holds 16 MiB of answers, far more than the pipe does.
    assert!(
        before_loss * SIZE >= 16 * 1024 * 1024,
        "only {before_loss} answers had waited"
    );
    let mut client = SlowClient {
        child,
        stdin,
        stdout,
    };
    assert_eq!(client.fields(&uri), expected_fields(2));
    client.end_well();
}
