// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens over the protocol (SPC-0320): lengths in the negotiated
//! position encoding, and `full/delta` of the legend's modifiers.

use serde_json::{Value, json};

use crate::session::session_on;

/// The groups of a response's `data`.
fn data_of(response: &Value) -> Vec<u64> {
    response["result"]["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{response}"))
        .iter()
        .map(|n| n.as_u64().expect("an integer"))
        .collect()
}

/// The code units `c` takes in `encoding`.
fn units(c: char, encoding: &str) -> u64 {
    match encoding {
        "utf-8" => c.len_utf8() as u64,
        "utf-16" => c.len_utf16() as u64,
        _ => 1,
    }
}

/// The byte offset `count` code units after byte `from`.
fn advance(text: &str, from: usize, count: u64, encoding: &str) -> usize {
    let mut seen = 0;
    for (byte, c) in text[from..].char_indices() {
        if seen >= count {
            assert_eq!(seen, count, "a token splits a character");
            return from + byte;
        }
        seen += units(c, encoding);
    }
    assert_eq!(seen, count, "a token ends past the text");
    text.len()
}

/// The text each token of `data` covers.
fn covered<'t>(text: &'t str, data: &[u64], encoding: &str) -> Vec<&'t str> {
    let lines: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let (mut line, mut column) = (0usize, 0u64);
    data.chunks(5)
        .map(|group| {
            if group[0] > 0 {
                column = 0;
            }
            line += usize::try_from(group[0]).expect("a line delta");
            column += group[1];
            let start = advance(text, lines[line], column, encoding);
            &text[start..advance(text, start, group[2], encoding)]
        })
        .collect()
}

/// Every token's length counts its own text in the negotiated encoding, on
/// one line or several, so non-ASCII text in a comment, a text block or a
/// raw string shifts no token.
#[tokio::test]
async fn token_lengths_are_measured_in_the_negotiated_encoding() {
    let java =
        "/* é 😀\n ü */\nclass A {\n  String s = \"\"\"\n    ñ 😀\n    \"\"\";\n  int é = 1;\n}\n";
    let kotlin =
        "/* é 😀\n ü */\nclass A {\n  val s = \"\"\"\n    ñ 😀\n  \"\"\"\n  val é = \"😀\"\n}\n";
    for (name, text, literal) in [
        ("A.java", java, "\"\"\"\n    ñ 😀\n    \"\"\""),
        ("A.kt", kotlin, "\n    ñ 😀\n  "),
    ] {
        for encoding in ["utf-8", "utf-16", "utf-32"] {
            for multiline in [true, false] {
                let capabilities = json!({
                    "general": {"positionEncodings": [encoding]},
                    "textDocument": {"semanticTokens": {
                        "requests": {"full": true},
                        "tokenTypes": [],
                        "tokenModifiers": [],
                        "formats": ["relative"],
                        "multilineTokenSupport": multiline
                    }}
                });
                let (mut client, _workspace, uris) =
                    session_on(&[(name, text)], capabilities).await;
                let full = client
                    .request(
                        2,
                        "textDocument/semanticTokens/full",
                        json!({"textDocument": {"uri": uris[0]}}),
                    )
                    .await;
                let found = covered(text, &data_of(&full), encoding);
                let what = format!("{name} {encoding} multiline {multiline}: {found:?}");
                let (comment, string): (&[&str], &[&str]) = if multiline {
                    (&["/* é 😀\n ü */"], &[literal])
                } else {
                    (&["/* é 😀", " ü */"], &["    ñ 😀"])
                };
                for piece in comment.iter().chain(string).chain(&["é"]) {
                    assert!(found.contains(piece), "{piece:?} in {what}");
                }
                assert!(
                    multiline || found.iter().all(|piece| !piece.contains('\n')),
                    "{what}"
                );
            }
        }
    }
}

/// `full/delta` carries a modifier that an edit changes, and applying it to
/// the old result gives the new one, in Java, Kotlin and a script.
#[tokio::test]
async fn a_delta_carries_changed_modifiers() {
    for (name, text, column, length, replacement) in [
        (
            "A.java",
            "class A { void f() { int n = 0; int m = n; } }\n",
            40,
            0,
            "n++; ",
        ),
        ("A.kt", "fun f() { val n = 0\n  n }\n", 10, 3, "var"),
        ("a.kts", "fun f() { val n = 0\n  n }\n", 10, 3, "var"),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let document = json!({"uri": uris[0]});
        let full = client
            .request(
                2,
                "textDocument/semanticTokens/full",
                json!({"textDocument": document}),
            )
            .await;
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uris[0], "version": 2},
                    "contentChanges": [{
                        "range": {
                            "start": {"line": 0, "character": column},
                            "end": {"line": 0, "character": column + length}
                        },
                        "text": replacement
                    }]
                }),
            )
            .await;
        let delta = client
            .request(
                3,
                "textDocument/semanticTokens/full/delta",
                json!({"textDocument": document, "previousResultId": full["result"]["resultId"]}),
            )
            .await;
        let after = client
            .request(
                4,
                "textDocument/semanticTokens/full",
                json!({"textDocument": document}),
            )
            .await;
        let mut applied = data_of(&full);
        for edit in delta["result"]["edits"]
            .as_array()
            .unwrap_or_else(|| panic!("{delta}"))
        {
            let start =
                usize::try_from(edit["start"].as_u64().expect("start")).expect("start fits");
            let deleted = usize::try_from(edit["deleteCount"].as_u64().expect("deleteCount"))
                .expect("deleteCount fits");
            let inserted: Vec<u64> = edit["data"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|n| n.as_u64().expect("an integer"))
                .collect();
            applied.splice(start..start + deleted, inserted);
        }
        assert_eq!(applied, data_of(&after), "{name}: {delta}");
        // Bit 11 of the legend is `mutable`.
        let mutable = |data: &[u64]| data.chunks(5).filter(|g| g[4] & (1 << 11) != 0).count();
        assert_eq!(mutable(&data_of(&full)), 0, "{name}: {full}");
        assert!(mutable(&applied) > 0, "{name}: {after}");
    }
}
