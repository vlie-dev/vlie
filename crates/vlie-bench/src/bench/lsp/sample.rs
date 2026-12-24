// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requests one session times at identifiers spread through the file.

use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::{Value, json};

use super::{Class, REQUEST_TIMEOUT, report};
use crate::lsp_client::Client;

/// How one method's request is built.
#[derive(Copy, Clone)]
pub(super) enum Shape {
    /// The document alone.
    Document,
    /// The document and a position.
    Position,
    /// The document and the whole text's range.
    WholeRange,
    /// The document and the range of one position.
    Range,
}

/// Every method measured, with its class and request shape.
pub(super) const METHODS: &[(&str, Class, Shape)] = &[
    (
        "textDocument/documentSymbol",
        Class::Syntax,
        Shape::Document,
    ),
    ("textDocument/foldingRange", Class::Syntax, Shape::Document),
    (
        "textDocument/selectionRange",
        Class::Syntax,
        Shape::Position,
    ),
    ("textDocument/documentLink", Class::Syntax, Shape::Document),
    (
        "textDocument/linkedEditingRange",
        Class::Syntax,
        Shape::Position,
    ),
    ("textDocument/hover", Class::Semantics, Shape::Position),
    ("textDocument/definition", Class::Semantics, Shape::Position),
    (
        "textDocument/typeDefinition",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/declaration",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/implementation",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/documentHighlight",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/inlayHint",
        Class::Semantics,
        Shape::WholeRange,
    ),
    ("textDocument/codeAction", Class::Semantics, Shape::Range),
    (
        "textDocument/prepareRename",
        Class::Semantics,
        Shape::Position,
    ),
    (
        "textDocument/inlineValue",
        Class::Semantics,
        Shape::WholeRange,
    ),
    ("textDocument/codeLens", Class::Semantics, Shape::Document),
    ("textDocument/diagnostic", Class::Semantics, Shape::Document),
    ("textDocument/completion", Class::Typing, Shape::Position),
    ("textDocument/signatureHelp", Class::Typing, Shape::Position),
    ("textDocument/references", Class::Workspace, Shape::Position),
    ("workspace/symbol", Class::Workspace, Shape::Position),
];

/// What one session's requests measured.
#[derive(Default)]
pub(super) struct Sampled {
    /// Each method's latencies in seconds.
    pub samples: BTreeMap<&'static str, Vec<f64>>,
    /// The error replies of each method with a hard limit, which are left
    /// out of its latencies: a fast error isn't a fast answer.
    pub errors: BTreeMap<&'static str, usize>,
}

/// Send every method's requests for the open document `uri`.
pub(super) fn sample(
    client: &mut Client,
    uri: &str,
    text: &str,
    positions: usize,
) -> Result<Sampled> {
    let at = identifiers(text, positions);
    let whole = json!({"start": {"line": 0, "character": 0}, "end": position(text, text.len())});
    let mut sampled = Sampled::default();
    for &(method, class, shape) in METHODS {
        let points: Vec<usize> = match shape {
            Shape::Document | Shape::WholeRange => vec![0; positions.clamp(1, 5)],
            Shape::Position | Shape::Range => at.clone(),
        };
        for offset in points {
            let here = position(text, offset);
            let document = json!({"uri": uri});
            let params = match (method, shape) {
                ("workspace/symbol", _) => {
                    json!({"query": word_at(text, offset)})
                }
                ("textDocument/references", _) => json!({
                    "textDocument": document, "position": here,
                    "context": {"includeDeclaration": false}
                }),
                ("textDocument/inlineValue", _) => json!({
                    "textDocument": document, "range": whole,
                    "context": {"frameId": 0, "stoppedLocation": whole}
                }),
                ("textDocument/codeAction", _) => json!({
                    "textDocument": document, "range": {"start": here, "end": here},
                    "context": {"diagnostics": []}
                }),
                ("textDocument/selectionRange", _) => {
                    json!({"textDocument": document, "positions": [here]})
                }
                (_, Shape::Document) => json!({"textDocument": document}),
                (_, Shape::WholeRange) => json!({"textDocument": document, "range": whole}),
                (_, Shape::Position | Shape::Range) => {
                    json!({"textDocument": document, "position": here})
                }
            };
            let response = client.request(method, params, REQUEST_TIMEOUT)?;
            if let Err(error) = &response.result
                && report::hard_limit(method).is_some()
            {
                let count = sampled.errors.entry(method).or_default();
                if *count == 0 {
                    eprintln!("{method} answered with an error: {error}");
                }
                *count += 1;
                continue;
            }
            // A workspace answer is a list a user waits on whole, so it's
            // timed to its last byte (REQ-3932).
            let took = match class {
                Class::Workspace => response.to_last_byte(),
                _ => response.latency(),
            };
            sampled
                .samples
                .entry(method)
                .or_default()
                .push(took.as_secs_f64());
        }
    }
    Ok(sampled)
}

/// Up to `count` offsets of identifiers spread evenly through `text`.
fn identifiers(text: &str, count: usize) -> Vec<usize> {
    const SKIP: &[&str] = &[
        "import",
        "package",
        "public",
        "private",
        "protected",
        "static",
        "final",
        "class",
        "return",
        "void",
        "new",
        "this",
        "val",
        "var",
        "fun",
        "override",
        "if",
        "else",
        "for",
        "while",
        "int",
        "boolean",
        "true",
        "false",
        "null",
    ];
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let starts = (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_')
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'));
        if starts {
            let end = (i..bytes.len())
                .find(|&j| !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_'))
                .unwrap_or(bytes.len());
            let word = &text[i..end];
            if word.len() > 2 && !SKIP.contains(&word) {
                found.push(i);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    if found.len() <= count {
        return found;
    }
    let step = found.len() as f64 / count as f64;
    (0..count)
        .map(|k| found[(k as f64 * step) as usize])
        .collect()
}

fn word_at(text: &str, offset: usize) -> String {
    text[offset..]
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect()
}

/// The protocol position of byte `offset`, in UTF-16 code units.
fn position(text: &str, offset: usize) -> Value {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let character: usize = before[start..].chars().map(char::len_utf16).sum();
    json!({"line": line, "character": character})
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};

    use super::*;

    /// A server over a socket that answers hover with an error when `fail`
    /// is set, and every other request with null.
    fn server(fail: bool) -> Client {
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
                let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
                if fail && request["method"] == "textDocument/hover" {
                    reply["error"] = json!({"code": -32603, "message": "failed"});
                } else {
                    reply["result"] = Value::Null;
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
            let answered = sample(&mut server(false), uri, text, 20).unwrap();
            assert_eq!(answered.samples["textDocument/hover"].len(), asked, "{uri}");
            assert!(answered.errors.is_empty(), "{uri}");

            let failed = sample(&mut server(true), uri, text, 20).unwrap();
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
    }
}
