// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requests one session times at identifiers spread through the file.

use std::collections::BTreeMap;
use std::io::Write as _;

use anyhow::Result;
use serde_json::{Value, json};

use super::{Class, REQUEST_TIMEOUT};
use vlie_bench_harness::facts::schema::Pos;
use vlie_bench_harness::lsp_client::Client;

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
    /// A references request at a private member or local of the document,
    /// which the project's facts choose.
    PrivateSymbol,
}

/// The name of the references request on a private symbol in the figures.
pub(super) const PRIVATE_REFERENCES: &str = "textDocument/references (private)";

/// The figure counting, over all runs, the private-references requests that
/// got no valid answer.
pub(super) const FAILED_LOOKUPS: &str = "failed lookups textDocument/references (private)";

/// Every request measured, named by its method, with its class and shape.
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
    (
        "textDocument/formatting",
        Class::Formatting,
        Shape::Document,
    ),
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
    // Ahead of the workspace request, whose positions could otherwise
    // compute a private symbol's answer first.
    (
        PRIVATE_REFERENCES,
        Class::PrivateReferences,
        Shape::PrivateSymbol,
    ),
    ("textDocument/references", Class::Workspace, Shape::Position),
    ("workspace/symbol", Class::Workspace, Shape::Position),
];

/// What one session's requests measured.
#[derive(Default)]
pub(super) struct Sampled {
    /// Each method's latencies in seconds.
    pub samples: BTreeMap<&'static str, Vec<f64>>,
    /// Unexpected error replies of each method, which are left
    /// out of its latencies: a fast error isn't a fast answer.
    pub errors: BTreeMap<&'static str, usize>,
    /// The private-references requests that got no valid answer.
    pub failed_lookups: usize,
}

impl Sampled {
    /// Keeps one request's latency. A private-references answer must also be
    /// a list of places in the asked document, `uri`, that holds `here`: javac
    /// resolved a use there, so any other answer is wrong, however fast.
    pub(super) fn keep(
        &mut self,
        (name, class): (&'static str, Class),
        took: f64,
        answer: &std::result::Result<Value, Value>,
        uri: &str,
        here: &Value,
    ) {
        if class == Class::PrivateReferences && !answers_at(answer, uri, here) {
            self.failed_lookups += 1;
        }
        self.samples.entry(name).or_default().push(took);
    }
}

/// Whether a references answer lists only places in `uri`, one of which holds
/// the position `here`.
fn answers_at(answer: &std::result::Result<Value, Value>, uri: &str, here: &Value) -> bool {
    let at = |position: &Value| Some((position["line"].as_u64()?, position["character"].as_u64()?));
    let Ok(Value::Array(found)) = answer else {
        return false;
    };
    let holds = |location: &Value| {
        let range = &location["range"];
        match (at(&range["start"]), at(here), at(&range["end"])) {
            (Some(start), Some(here), Some(end)) => start <= here && here < end,
            _ => false,
        }
    };
    found.iter().all(|location| location["uri"] == uri) && found.iter().any(holds)
}

/// REQ-1450 permits prepareRename to refuse declarations the editor cannot
/// change. Other request failures, including unavailable analysis, remain errors.
fn expected_refusal(method: &str, error: &Value) -> bool {
    method == "textDocument/prepareRename"
        && error["code"] == -32803
        && matches!(
            error["message"].as_str(),
            Some(
                "can't rename a library declaration"
                    | "can't rename a library declaration or its override"
                    | "can't rename a generated declaration"
                    | "can't rename a program's `main`"
                    | "can't rename `toString`, which the standard library calls"
            )
        )
}

/// Send every method's requests for the open document `uri`, asking for
/// references to a private symbol at each of `private`.
pub(super) fn sample(
    client: &mut Client,
    uri: &str,
    text: &str,
    positions: usize,
    private: &[Pos],
    short_uri: Option<&str>,
) -> Result<Sampled> {
    // Each identifier's byte offset, for the request that names a word, and
    // its protocol position.
    let at: Vec<(usize, Value)> = identifiers(text, positions)
        .into_iter()
        .map(|offset| (offset, position(text, offset)))
        .collect();
    let whole = json!({"start": {"line": 0, "character": 0}, "end": position(text, text.len())});
    let mut sampled = Sampled::default();
    for &(name, class, shape) in METHODS {
        let uri = if class == Class::Formatting {
            let Some(uri) = short_uri else { continue };
            uri
        } else {
            uri
        };
        let points: Vec<(usize, Value)> = match shape {
            Shape::Document | Shape::WholeRange => {
                vec![(0, position(text, 0)); positions.clamp(1, 5)]
            }
            Shape::Position | Shape::Range => at.clone(),
            Shape::PrivateSymbol => private
                .iter()
                .map(|at| {
                    let here = json!({"line": at.line(), "character": at.character()});
                    (0, here)
                })
                .collect(),
        };
        let method = match shape {
            Shape::PrivateSymbol => "textDocument/references",
            _ => name,
        };
        for (offset, here) in points {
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
                ("textDocument/formatting", _) => json!({
                    "textDocument": document, "options": {"tabSize": 4, "insertSpaces": true}
                }),
                ("textDocument/selectionRange", _) => {
                    json!({"textDocument": document, "positions": [here]})
                }
                (_, Shape::Document) => json!({"textDocument": document}),
                (_, Shape::WholeRange) => json!({"textDocument": document, "range": whole}),
                (_, Shape::Position | Shape::Range | Shape::PrivateSymbol) => {
                    json!({"textDocument": document, "position": here})
                }
            };
            let response = client.request(method, params, REQUEST_TIMEOUT)?;
            if let Err(error) = &response.result
                && class != Class::PrivateReferences
                && !expected_refusal(method, error)
            {
                let count = sampled.errors.entry(method).or_default();
                if *count == 0 {
                    let _ = writeln!(
                        std::io::stderr(),
                        "{method} answered with an error: {error}"
                    );
                }
                *count += 1;
                continue;
            }
            // A workspace answer is a list a user waits on whole, so it's
            // timed to its last byte (REQ-3932).
            let took = match class {
                Class::PrivateReferences | Class::Workspace | Class::Formatting => {
                    response.to_last_byte()
                }
                _ => response.latency(),
            };
            sampled.keep(
                (name, class),
                took.as_secs_f64(),
                &response.result,
                uri,
                &here,
            );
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
pub(super) fn position(text: &str, offset: usize) -> Value {
    let end = text.floor_char_boundary(offset.min(text.len()));
    let before = &text[..end];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let character: usize = before[start..].chars().map(char::len_utf16).sum();
    json!({"line": line, "character": character})
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};

    use super::*;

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
    pub(in crate::lsp) fn test_server(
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
