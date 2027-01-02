// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use async_lsp::{AnyNotification, AnyRequest, ErrorCode, LspService as _};
use gen_lsp_types::{SemanticTokensEdit, Uri};
use serde_json::{Value, json};
use tower::Service as _;
use vlie_lsp::router::Router;
use vlie_lsp::semantic::edit;
use vlie_lsp::server::ServerState;
use vlie_lsp::uri;
use vlie_salsa::AvailabilityLevel;

use crate::session::session_on;

#[test]
fn a_delta_replaces_only_the_changed_groups() {
    let old = [0, 0, 5, 2, 1, 1, 2, 3, 11, 0, 0, 4, 3, 7, 0];
    let new = [0, 0, 5, 2, 1, 1, 2, 4, 11, 0, 0, 4, 3, 7, 0];
    assert_eq!(
        edit(&old, &new),
        [SemanticTokensEdit {
            start: 5,
            delete_count: 5,
            data: Some(vec![1, 2, 4, 11, 0]),
        }]
    );
    assert!(edit(&old, &old).is_empty());
    // A group appended at the end deletes nothing.
    let longer: Vec<u32> = old.iter().copied().chain([1, 0, 2, 7, 0]).collect();
    assert_eq!(
        edit(&old, &longer),
        [SemanticTokensEdit {
            start: 15,
            delete_count: 0,
            data: Some(vec![1, 0, 2, 7, 0]),
        }]
    );
    // Pure deletion omits `data` (`None`) instead of sending an empty array.
    assert_eq!(
        edit(&longer, &old),
        [SemanticTokensEdit {
            start: 15,
            delete_count: 5,
            data: None,
        }]
    );
}

/// The groups of a JSON-RPC response's `result.data`.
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
                json!({
                    "textDocument": document,
                    "previousResultId": full["result"]["resultId"],
                }),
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
        for item in delta["result"]["edits"]
            .as_array()
            .unwrap_or_else(|| panic!("{delta}"))
        {
            let start =
                usize::try_from(item["start"].as_u64().expect("start")).expect("start fits");
            let deleted = usize::try_from(item["deleteCount"].as_u64().expect("deleteCount"))
                .expect("deleteCount fits");
            let inserted: Vec<u64> = item["data"]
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

fn req(method: &str, params: Value) -> AnyRequest {
    let mut body = serde_json::Map::new();
    body.insert("id".into(), Value::from(1));
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn note(method: &str, params: Value) -> AnyNotification {
    let mut body = serde_json::Map::new();
    body.insert("method".into(), Value::from(method));
    body.insert("params".into(), params);
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn router_on(
    dir: &Path,
    files: &[(&str, &str)],
    capabilities: Value,
) -> (Router<ServerState>, Vec<Uri>) {
    let client = vlie_lsp_tests::state::closed_client();
    client.filter().set_client(capabilities);
    let mut router = vlie_lsp::router(client);
    let mut uris = Vec::with_capacity(files.len());
    for &(name, text) in files {
        let file_uri = uri::from_path(&dir.join(name));
        let lang = if name.ends_with(".java") {
            "java"
        } else {
            "kotlin"
        };
        let _ = router.notify(note(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": file_uri, "languageId": lang, "version": 1, "text": text}
            }),
        ));
        uris.push(file_uri);
    }
    router
        .state_mut()
        .workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    (router, uris)
}

fn raw_data(result: &Value) -> Vec<u64> {
    result["data"]
        .as_array()
        .unwrap_or_else(|| panic!("{result}"))
        .iter()
        .map(|n| n.as_u64().unwrap())
        .collect()
}

#[tokio::test]
async fn delta_handles_no_change_insert_delete_and_unknown_previous_result_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let java = "class Box {\n    int first = 1;\n}\n";
    let (mut router, uris) = router_on(dir.path(), &[("Box.java", java)], json!({}));

    let full = router
        .call(req(
            "textDocument/semanticTokens/full",
            json!({"textDocument": {"uri": uris[0]}}),
        ))
        .await
        .unwrap();
    let id1 = full["resultId"].as_str().unwrap().to_owned();

    // 1. Unchanged document produces an empty `edits` array.
    let no_change = router
        .call(req(
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": {"uri": uris[0]}, "previousResultId": id1}),
        ))
        .await
        .unwrap();
    assert_eq!(no_change["edits"], json!([]));
    let id2 = no_change["resultId"].as_str().unwrap().to_owned();

    // 2. Inserting a second field produces a delta with `data` inserting the new tokens.
    let expanded = "class Box {\n    int first = 1;\n    int second = 2;\n}\n";
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 2},
            "contentChanges": [{"text": expanded}],
        }),
    ));
    let ins_delta = router
        .call(req(
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": {"uri": uris[0]}, "previousResultId": id2}),
        ))
        .await
        .unwrap();
    let ins_edits = ins_delta["edits"].as_array().unwrap();
    assert_eq!(ins_edits.len(), 1);
    assert!(
        ins_edits[0]["data"]
            .as_array()
            .is_some_and(|d| !d.is_empty())
    );
    let id3 = ins_delta["resultId"].as_str().unwrap().to_owned();

    // 3. Deleting the second field produces a deletion delta returning to the original tokens.
    let _ = router.notify(note(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uris[0], "version": 3},
            "contentChanges": [{"text": java}],
        }),
    ));
    let del_delta = router
        .call(req(
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": {"uri": uris[0]}, "previousResultId": id3}),
        ))
        .await
        .unwrap();
    let del_edits = del_delta["edits"].as_array().unwrap();
    assert_eq!(del_edits.len(), 1);
    assert!(del_edits[0]["deleteCount"].as_u64().unwrap() > 0);

    // 4. An unknown `previousResultId` falls back to returning full `SemanticTokens` (`data`).
    let fallback = router
        .call(req(
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": {"uri": uris[0]}, "previousResultId": "unknown-result-id"}),
        ))
        .await
        .unwrap();
    assert!(fallback.get("edits").is_none());
    assert_eq!(raw_data(&fallback), raw_data(&full));
}

#[tokio::test]
async fn range_requests_split_crossing_multiline_tokens_and_reject_unsupported_formats() {
    let dir = tempfile::tempdir().unwrap();
    let kotlin = "\
/* header line
   visible comment
   footer line */
class View {
    val shown = 1
    val hidden = 2
}
";
    let multiline_caps = json!({
        "textDocument": {"semanticTokens": {"multilineTokenSupport": true, "formats": ["relative"]}}
    });
    let (mut router, uris) = router_on(dir.path(), &[("View.kt", kotlin)], multiline_caps);

    // Requesting lines 1..=4 splits the crossing block comment so line 1 is colored,
    // includes `View` and `shown`, and excludes `hidden` on line 5.
    let ranged = router
        .call(req(
            "textDocument/semanticTokens/range",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 1, "character": 0},
                    "end": {"line": 4, "character": 20}
                },
            }),
        ))
        .await
        .unwrap();
    assert!(ranged.get("resultId").is_none());
    let pieces = covered(kotlin, &raw_data(&ranged), "utf-16");
    assert!(pieces.contains(&"   visible comment"), "{pieces:?}");
    assert!(
        pieces.contains(&"View") && pieces.contains(&"shown"),
        "{pieces:?}"
    );
    assert!(!pieces.contains(&"hidden"), "{pieces:?}");

    // An empty range returns no tokens, while a reversed range normalizes cleanly.
    let empty = router
        .call(req(
            "textDocument/semanticTokens/range",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {"start": {"line": 4, "character": 4}, "end": {"line": 4, "character": 4}},
            }),
        ))
        .await
        .unwrap();
    assert_eq!(empty["data"], json!([]));

    let reversed = router
        .call(req(
            "textDocument/semanticTokens/range",
            json!({
                "textDocument": {"uri": uris[0]},
                "range": {
                    "start": {"line": 4, "character": 20},
                    "end": {"line": 1, "character": 0}
                },
            }),
        ))
        .await
        .unwrap();
    assert_eq!(raw_data(&reversed), raw_data(&ranged));

    // Clients declaring no supported token format ("relative" absent) are refused with
    // REQUEST_FAILED across all three semantic token endpoints.
    let (mut bad_fmt, bad_uris) = router_on(
        dir.path(),
        &[("Bad.kt", kotlin)],
        json!({"textDocument": {"semanticTokens": {"formats": ["other"]}}}),
    );
    for (method, params) in [
        (
            "textDocument/semanticTokens/full",
            json!({"textDocument": {"uri": bad_uris[0]}}),
        ),
        (
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": {"uri": bad_uris[0]}, "previousResultId": "1"}),
        ),
        (
            "textDocument/semanticTokens/range",
            json!({
                "textDocument": {"uri": bad_uris[0]},
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 2, "character": 0}},
            }),
        ),
    ] {
        let err = bad_fmt.call(req(method, params)).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::REQUEST_FAILED, "{method}");
    }
}
