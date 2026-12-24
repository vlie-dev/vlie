// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;

use super::*;

/// How the scripted server departs from a good one.
#[derive(Copy, Clone)]
enum Fault {
    None,
    /// An error reply to this method.
    Error(&'static str),
    /// This result for this method.
    Answer(&'static str, &'static str),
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
    let log = received.try_iter().collect();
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
            samples.iter().all(|s| s.1 >= PAUSE.as_secs_f64()),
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
        assert_eq!(methods, [one.clone(), one].concat());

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

/// An error or a malformed answer fails the session: it is no sample.
#[test]
fn a_bad_answer_fails_the_sampling() {
    const FULL: &str = "textDocument/semanticTokens/full";
    const DELTA: &str = "textDocument/semanticTokens/full/delta";
    const RANGE: &str = "textDocument/semanticTokens/range";
    for fault in [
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
