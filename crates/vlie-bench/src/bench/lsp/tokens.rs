// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens of a file of about 1,000 lines, the size their budgets
//! name (REQ-1380, REQ-1381, REQ-8385).
//!
//! A cold request is the first one after an edit, sent once the document's
//! diagnostics have arrived, so the file is analyzed and no earlier request
//! has asked for the new text's tokens. A warm request repeats it on the
//! same text. Every request is timed to its last byte.
//!
//! A cold full request is also given the time of its computation alone,
//! which the server logs under the answer's result id ([`LOG_FILTER`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::sources::source_files;
use super::{REQUEST_TIMEOUT, file_uri, readiness};
use crate::bench::budgets::Budget as Threshold;
use crate::bench::record::Bound;
use crate::lsp_client::Client;

/// The line count a measured file is chosen by, and how far from it a file
/// may be.
const LINES: usize = 1_000;
const TOLERANCE: usize = 100;

/// The lines a range request asks for.
const RANGE_LINES: usize = 100;

/// How long the line with a computation's time may trail its answer.
const LOG_TIMEOUT: Duration = Duration::from_secs(10);

/// The server's log filter, in `VLIE_LOG`, under which it logs what each
/// full request's computation took.
pub(super) const LOG_FILTER: &str = "warn,vlie_lsp::semantic=debug";

pub(super) const FULL_COLD: &str = "semanticTokens/full, cold";
pub(super) const COMPUTE_COLD: &str = "semanticTokens/full, computation";
pub(super) const FULL_WARM: &str = "semanticTokens/full, warm";
const DELTA_COLD: &str = "semanticTokens/full/delta, cold";
pub(super) const DELTA_WARM: &str = "semanticTokens/full/delta, warm";
const RANGE_COLD: &str = "semanticTokens/range, cold";
const RANGE_WARM: &str = "semanticTokens/range, warm";

/// Every row measured, with its budget at p95, if it has one: REQ-1380's for
/// a cold full request, REQ-8385's for its computation, REQ-1381's for a
/// cached delta.
pub(super) const ROWS: &[(&str, Option<Bound>)] = &[
    (FULL_COLD, Some(Threshold::ColdFullTokens.bound())),
    (COMPUTE_COLD, Some(Threshold::SemanticTokens.bound())),
    (FULL_WARM, None),
    (DELTA_COLD, None),
    (DELTA_WARM, Some(Threshold::CachedDeltaTokens.bound())),
    (RANGE_COLD, None),
    (RANGE_WARM, None),
];

/// Each row's latencies in seconds.
pub(super) type Samples = Vec<(&'static str, f64)>;

/// The source file of `language` under `dir` nearest [`LINES`] lines, within
/// [`TOLERANCE`] of it, ties broken by path, so two runs measure the same
/// file. `Ok(None)` when every source was read and none has the size.
pub(super) fn tokens_file(dir: &Path, language: &str) -> Result<Option<PathBuf>> {
    Ok(source_files(dir, language)?
        .into_iter()
        .map(|(lines, path)| (lines.abs_diff(LINES), path))
        .filter(|(off, _)| *off <= TOLERANCE)
        .min()
        .map(|(_, path)| path))
}

/// Time `rounds` rounds of full, delta and range requests on `file`, which
/// is opened unless it is `open` already.
pub(super) fn sample(
    client: &mut Client,
    file: &Path,
    open: &str,
    rounds: usize,
) -> Result<Samples> {
    let text = std::fs::read_to_string(file)?;
    let uri = file_uri(file);
    if uri != open {
        let language = if file.extension().is_some_and(|e| e == "kt") {
            "kotlin"
        } else {
            "java"
        };
        client.open(&uri, language, &text)?;
    }
    let mut document = Document {
        client,
        uri,
        line: text.lines().count() / 2,
        edited: false,
    };
    let lines = text.lines().count();
    let mut samples = Samples::new();
    for round in 0..rounds {
        document.edit()?;
        let (took, id) = document.full()?;
        samples.push((FULL_COLD, took));
        samples.push((COMPUTE_COLD, document.computation(&id)?));
        let (took, mut id) = document.full()?;
        samples.push((FULL_WARM, took));

        document.edit()?;
        for row in [DELTA_COLD, DELTA_WARM] {
            let (took, next) = document.delta(&id)?;
            samples.push((row, took));
            id = next;
        }

        document.edit()?;
        let start = lines.saturating_sub(RANGE_LINES) * round / rounds.max(1);
        for row in [RANGE_COLD, RANGE_WARM] {
            samples.push((row, document.range(start)?));
        }
    }
    if document.edited {
        document.edit()?;
    }
    if document.uri != open {
        document.client.close(&document.uri)?;
    }
    Ok(samples)
}

/// The open document under measurement.
struct Document<'a> {
    client: &'a mut Client,
    uri: String,
    /// The line each edit types a space on.
    line: usize,
    /// Whether that space is there now.
    edited: bool,
}

impl Document<'_> {
    /// Type a space in the middle of the file, or delete it again, and wait
    /// for the diagnostics of the new text, so the file is analyzed. A pull
    /// that the server cancels for a newer revision is sent again.
    fn edit(&mut self) -> Result<()> {
        let start = json!({"line": self.line, "character": 0});
        let (end, text) = if self.edited {
            (json!({"line": self.line, "character": 1}), "")
        } else {
            (start.clone(), " ")
        };
        self.client.change(
            &self.uri,
            json!([{"range": {"start": start, "end": end}, "text": text}]),
        )?;
        self.edited = !self.edited;
        readiness(self.client, &self.uri, REQUEST_TIMEOUT)
            .context("textDocument/diagnostic answered with an error")?;
        Ok(())
    }

    /// Send a request about this document: how long its whole answer took,
    /// and the answer.
    fn request(&mut self, method: &str, mut params: Value) -> Result<(Duration, Value)> {
        params["textDocument"] = json!({"uri": self.uri});
        let response = self.client.request(method, params, REQUEST_TIMEOUT)?;
        let took = response.to_last_byte();
        match response.result {
            Ok(answer) => Ok((took, answer)),
            Err(error) => bail!("{method} answered with an error: {error}"),
        }
    }

    /// A full request: its seconds and result id. An answer with no tokens
    /// times nothing, so it fails the session.
    fn full(&mut self) -> Result<(f64, String)> {
        let (took, answer) = self.request("textDocument/semanticTokens/full", json!({}))?;
        if answer["data"].as_array().is_none_or(Vec::is_empty) {
            bail!("no semantic tokens for {}", self.uri);
        }
        Ok((took.as_secs_f64(), self.result_id(&answer)?))
    }

    /// The seconds the server logged for computing the answer `id`. The line
    /// travels apart from the answer, so it may arrive after it.
    fn computation(&mut self, id: &str) -> Result<f64> {
        let line = format!("semantic tokens {id} computed in ");
        let took = |message: &Value| {
            let message = message["params"]["message"].as_str()?;
            let (_, took) = message.split_once(&line)?;
            took.strip_suffix(" us")?.parse::<u64>().ok()
        };
        let logged = self
            .client
            .wait_notification(LOG_TIMEOUT, |m| took(m).is_some())
            .with_context(|| format!("no computation time for the tokens of {}", self.uri))?;
        match took(&logged.value) {
            Some(micros) => Ok(micros as f64 / 1e6),
            None => bail!("no computation time for the tokens of {}", self.uri),
        }
    }

    fn delta(&mut self, previous: &str) -> Result<(f64, String)> {
        let (took, answer) = self.request(
            "textDocument/semanticTokens/full/delta",
            json!({"previousResultId": previous}),
        )?;
        if !answer["edits"].is_array() {
            bail!("no semantic tokens delta for {}", self.uri);
        }
        Ok((took.as_secs_f64(), self.result_id(&answer)?))
    }

    /// The id the next delta names.
    fn result_id(&self, answer: &Value) -> Result<String> {
        match answer["resultId"].as_str() {
            Some(id) => Ok(id.to_string()),
            None => bail!("semantic tokens without a result id for {}", self.uri),
        }
    }

    /// A request for the [`RANGE_LINES`] lines from `start`.
    fn range(&mut self, start: usize) -> Result<f64> {
        let range = json!({
            "start": {"line": start, "character": 0},
            "end": {"line": start + RANGE_LINES, "character": 0},
        });
        let (took, answer) =
            self.request("textDocument/semanticTokens/range", json!({"range": range}))?;
        if !answer["data"].is_array() {
            bail!("no semantic tokens range for {}", self.uri);
        }
        Ok(took.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    use super::*;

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
        use crate::lsp_client::tests::{connected, frame};

        let (mut client, mut server) = connected();
        let note = json!({
            "jsonrpc": "2.0",
            "method": "$/logTrace",
            "params": {"message": "DEBUG semantic tokens 7 computed in 5000000000 us"}
        });
        server.write_all(&frame(&note)).unwrap();
        let mut document = Document {
            client: &mut client,
            uri: "file:///A.java".to_string(),
            line: 0,
            edited: false,
        };
        let seconds = document.computation("7").unwrap();
        assert_eq!(seconds, 5000.0);
    }
}
