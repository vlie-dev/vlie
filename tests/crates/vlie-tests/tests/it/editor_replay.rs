// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;
use rustc_hash::FxHashSet;
use vlie_ipc::jsonrpc::{Envelope, FrameDecoder};

use serde_json::{Value, json};
use vlie::editor_replay::{Mirror, folder_changes, frame, with_id};
use vlie_ipc::jsonrpc::encode;

fn notification(method: &str, params: Value) -> Value {
    let mut message = json!({"jsonrpc": "2.0", "method": method});
    message["params"] = params;
    message
}

/// The encodings used to independently compute expected positions.
#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16,
    Utf32,
}

fn negotiated(encoding: Encoding) -> Mirror {
    let encoding = match encoding {
        Encoding::Utf8 => "utf-8",
        Encoding::Utf16 => "utf-16",
        Encoding::Utf32 => "utf-32",
    };
    let mut mirror = Mirror::default();
    mirror.record(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}));
    mirror.answer(&json!({"jsonrpc": "2.0", "id": 1,
        "result": {"capabilities": {"positionEncoding": encoding}}}));
    mirror
}

#[test]
fn edits_use_negotiated_code_units_and_latest_version() {
    for (encoding, start, end) in [
        (Encoding::Utf8, 4, 5),
        (Encoding::Utf16, 2, 3),
        (Encoding::Utf32, 1, 2),
    ] {
        let mut mirror = negotiated(encoding);
        mirror.record(&notification(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":"file:///A.kt","languageId":"kotlin","version":1,"text":"😀a\r\nb"
            }}),
        ));
        mirror.record(&notification("textDocument/didChange", json!({"textDocument":{"uri":"file:///A.kt","version":2},"contentChanges":[
            {"range":{"start":{"line":0,"character":start},"end":{"line":0,"character":end}},"text":"X"},
            {"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":1}},"text":"Y"}
        ]})));
        let replay = mirror.replay();
        assert_eq!(replay[0]["params"]["textDocument"]["text"], "😀X\r\nY");
        assert_eq!(replay[0]["params"]["textDocument"]["version"], 2);
        mirror.record(&notification(
            "textDocument/didClose",
            json!({"textDocument":{"uri":"file:///A.kt"}}),
        ));
        assert!(mirror.replay().is_empty());
    }
}

#[test]
fn replay_ignores_stale_changes_and_accepts_reopened_documents() {
    for (uri, language) in [("file:///A.java", "java"), ("file:///A.kt", "kotlin")] {
        let mut mirror = Mirror::default();
        let open = |text: &str| {
            notification(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": language, "version": 1, "text": text
                }}),
            )
        };
        let change = |version, changes| {
            notification(
                "textDocument/didChange",
                json!({"textDocument": {"uri": uri, "version": version},
                       "contentChanges": changes}),
            )
        };
        mirror.record(&open("class A {}"));
        mirror.record(&change(3, json!([{"text": "class Edited {}"}])));
        mirror.record(&change(2, json!([{"text": "class Old {}"}])));
        mirror.record(&change(
            3,
            json!([{
                "range": {"start": {"line": 0, "character": 6},
                          "end": {"line": 0, "character": 12}},
                "text": "Duplicate"
            }]),
        ));
        let replay = mirror.replay();
        assert_eq!(
            replay[0]["params"]["textDocument"]["text"],
            "class Edited {}"
        );
        assert_eq!(replay[0]["params"]["textDocument"]["version"], 3);

        // The version sequence belongs to an opened document, so opening
        // it again can safely start a new sequence at version 1.
        mirror.record(&notification(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        ));
        mirror.record(&open("class Reopened {}"));
        mirror.record(&change(2, json!([{"text": "class Next {}"}])));
        let replay = mirror.replay();
        assert_eq!(replay[0]["params"]["textDocument"]["text"], "class Next {}");
        assert_eq!(replay[0]["params"]["textDocument"]["version"], 2);
    }
}

#[test]
fn only_outstanding_requests_are_rejected_after_loss() {
    let mut mirror = Mirror::default();
    for id in [
        json!(17),
        json!("finished"),
        json!("17"),
        json!("hover"),
        json!(17),
    ] {
        mirror.record(&json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover"}));
    }
    mirror.answer(&json!({"jsonrpc":"2.0","id":"finished","result":null}));
    let rejected = mirror.cancel_pending();
    assert_eq!(rejected.len(), 4);
    assert_eq!(rejected[0]["id"], 17);
    assert_eq!(rejected[1]["id"], "17");
    assert_eq!(rejected[2]["id"], "hover");
    assert_eq!(rejected[3]["id"], 17);
    assert!(
        rejected
            .iter()
            .all(|message| message["error"]["code"] == -32801)
    );
    assert!(mirror.cancel_pending().is_empty());
    mirror.await_answer(json!(17));
    mirror.await_answer(json!(17));
    mirror.answer(&json!({"jsonrpc":"2.0","id":17,"result":null}));
    assert_eq!(mirror.cancel_pending().len(), 1);
}

#[test]
fn replay_keeps_folder_order_latest_configuration_and_open_documents() {
    let mut mirror = Mirror::default();
    let folder = |name| json!({"uri":format!("file:///{name}"),"name":name});
    mirror.record(
        &json!({"id":1,"method":"initialize","params":{"workspaceFolders":[folder("old")]}}),
    );
    mirror.record(&notification("initialized", json!({})));
    mirror.record(&notification(
        "workspace/didChangeWorkspaceFolders",
        json!({"event":{
            "added":[folder("z"),folder("a")],"removed":[folder("old")]
        }}),
    ));
    mirror.record(&notification(
        "workspace/didChangeWorkspaceFolders",
        json!({"event":{
            "added":[folder("b")],"removed":[folder("a")]
        }}),
    ));
    for sync in ["ask", "automatic"] {
        mirror.record(&notification(
            "workspace/didChangeConfiguration",
            json!({"settings":{"vlie":{"sync":sync}}}),
        ));
    }
    mirror.record(&notification(
        "textDocument/didOpen",
        json!({"textDocument":{
            "uri":"file:///A.java","languageId":"java","version":1,"text":"class A {}"
        }}),
    ));
    mirror.record(&notification("textDocument/didChange", json!({"textDocument":{"uri":"file:///A.java","version":3},"contentChanges":[{"text":"class A { int unsaved; }"}]})));
    let replay = mirror.replay();
    assert_eq!(replay[0]["method"], "initialized");
    assert_eq!(
        replay[1]["params"]["event"]["added"],
        json!([folder("z"), folder("b")])
    );
    assert_eq!(replay[2]["params"]["settings"]["vlie"]["sync"], "automatic");
    assert_eq!(replay[3]["params"]["textDocument"]["version"], 3);
    assert_eq!(
        replay[3]["params"]["textDocument"]["text"],
        "class A { int unsaved; }"
    );
}

/// REQ-9810: the mirror leaves out a change the server drops.
#[test]
fn replay_folder_removals_use_one_lookup_per_initial_folder() {
    let folders: Vec<_> = (0..256)
        .map(
            |index| json!({"uri":format!("file:///folder{index}"),"name":format!("folder{index}")}),
        )
        .collect();
    let mut mirror = Mirror::default();
    mirror.record(&json!({"id":1,"method":"initialize","params":{"workspaceFolders":folders}}));
    let removed = [folders[1].clone(), folders[128].clone()];
    let added = [
        folders[1].clone(),
        folders[1].clone(),
        folders[2].clone(),
        json!({"uri":"file:///invalid", "name":42}),
    ];
    mirror.record(&notification(
        "workspace/didChangeWorkspaceFolders",
        json!({"event":{
            "removed":[&removed[0], &removed[1], &removed[0], {"uri":42}],
            "added":added
        }}),
    ));
    let replay = mirror.replay();
    assert_eq!(replay[0]["params"]["event"]["removed"], json!(removed));
    assert_eq!(replay[0]["params"]["event"]["added"], json!([folders[1]]));
    assert_eq!(replay.len(), 1);

    let mut current: Vec<_> = folders
        .iter()
        .enumerate()
        .filter(|(index, _)| !matches!(*index, 1 | 128))
        .map(|(_, folder)| folder.clone())
        .collect();
    current.push(folders[1].clone());
    // Observe the actual membership operation used by the diff algorithm.
    // The empty-current sibling also needs one lookup of every initial URI.
    for (current, expected_added, expected_removed) in [
        (current.as_slice(), &folders[1..2], removed.as_slice()),
        (&[][..], &[][..], folders.as_slice()),
    ] {
        let mut looked_up = Vec::new();
        let (added, removed) = folder_changes(&folders, current, {
            let looked_up = &mut looked_up;
            move |retained| {
                let index: FxHashSet<_> = retained.iter().map(|folder| &folder["uri"]).collect();
                move |uri: &Value| {
                    looked_up.push(uri.clone());
                    index.contains(uri)
                }
            }
        });
        assert_eq!(added, expected_added);
        assert_eq!(removed, expected_removed.iter().collect::<Vec<_>>());
        assert_eq!(
            looked_up,
            folders
                .iter()
                .map(|folder| folder["uri"].clone())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn frames_survive_arbitrary_chunk_boundaries() {
    let message = notification("test", json!("😀"));
    let bytes = frame(&message);
    let mut frames = FrameDecoder::default();
    for byte in &bytes[..bytes.len() - 1] {
        frames.push(&[*byte]);
        assert!(frames.next_frame().unwrap().is_none());
    }
    frames.push(&bytes[bytes.len() - 1..]);
    frames.push(&bytes);
    assert_eq!(
        frames.next_frame().unwrap().unwrap().body,
        message.to_string().as_bytes()
    );
    assert_eq!(
        frames.next_frame().unwrap().unwrap().body,
        message.to_string().as_bytes()
    );
    assert!(frames.next_frame().unwrap().is_none());
}

#[test]
fn a_change_past_the_range_of_a_uinteger_is_not_mirrored() {
    for (character, text) in [
        (i32::MAX.unsigned_abs(), "AB"),
        (1 << 31, "A"),
        (u32::MAX, "A"),
    ] {
        let mut mirror = Mirror::default();
        mirror.record(&notification(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":"file:///A.java","languageId":"java","version":1,"text":"A"
            }}),
        ));
        let position = json!({"line": 0, "character": character});
        mirror.record(&notification(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": "file:///A.java", "version": 2},
                "contentChanges": [{"range": {"start": position, "end": position}, "text": "B"}]
            }),
        ));
        assert_eq!(
            mirror.replay()[0]["params"]["textDocument"]["text"],
            text,
            "{character}"
        );
    }
}

#[test]
fn trace_null_range_and_refresh_capabilities_are_mirrored() {
    let mut mirror = Mirror::default();
    mirror.record(&json!({"id":1,"method":"initialize","params":{"trace":"off","capabilities":{"workspace":{"semanticTokens":{"refreshSupport":true}}}}}));
    mirror.record(&notification("$/setTrace", json!({"value":"verbose"})));
    assert_eq!(mirror.initialize().unwrap()["params"]["trace"], "verbose");
    assert_eq!(
        mirror.refresh_methods().collect::<Vec<_>>(),
        ["workspace/semanticTokens/refresh"]
    );
    mirror.record(&notification("textDocument/didOpen", json!({"textDocument":{"uri":"file:///A.java","languageId":"java","version":1,"text":"old"}})));
    mirror.record(&notification("textDocument/didChange", json!({"textDocument":{"uri":"file:///A.java","version":2},"contentChanges":[{"range":null,"text":"new"}]})));
    let replay = mirror.replay();
    assert_eq!(replay[0]["params"]["textDocument"]["text"], "new");
    assert_eq!(replay[0]["params"]["textDocument"]["version"], 2);
}

#[test]
fn nested_payload_is_forwarded_and_only_the_id_is_rewritten() {
    let nested = format!("{}null{}", "{\"parent\":".repeat(204), "}".repeat(204));
    let body =
        format!(r#"{{ "jsonrpc":"2.0", "id":7, "method":"workspace/test", "params":{nested} }}"#);
    let mut frames = FrameDecoder::default();
    frames.push(&encode(body.as_bytes()));
    let message = frames.next_frame().unwrap().unwrap();
    let Envelope::Request { id, .. } = Envelope::read(&message).unwrap() else {
        panic!("a request");
    };
    assert_eq!(id.to_value(), 7);
    let rewritten = body.replacen("\"id\":7", "\"id\":\"replacement\"", 1);
    assert_eq!(
        with_id(&message, id, &json!("replacement")),
        encode(rewritten.as_bytes())
    );
    assert_eq!(message.body, body.as_bytes());
}

#[test]
fn malformed_frames_are_rejected() {
    use vlie_ipc::jsonrpc::MAX_HEADER;

    for bad in [
        b"Content-Type: application/vscode-jsonrpc\r\n\r\n{}".as_slice(),
        b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
        b"Content-Length: nope\r\n\r\n{}".as_slice(),
        b"Content-Length: 18446744073709551615\r\n\r\n{}".as_slice(),
        b"BadHeader\r\n\r\n{}".as_slice(),
    ] {
        let mut frames = FrameDecoder::default();
        frames.push(bad);
        assert!(frames.next_frame().is_err(), "{bad:?}");
    }
    let mut frames = FrameDecoder::default();
    frames.push(&vec![b'x'; MAX_HEADER + 4]);
    assert!(frames.next_frame().is_err());
    let mut frames = FrameDecoder::default();
    frames.push(b"Content-Length: 67108865\r\n\r\n");
    assert!(frames.next_frame().is_err());

    let mut header = b"Content-Length: 2\r\nX-Test: ".to_vec();
    header.resize(MAX_HEADER, b'x');
    header.extend_from_slice(b"\r\n\r\n{}");
    for split in MAX_HEADER..MAX_HEADER + 4 {
        let mut frames = FrameDecoder::default();
        frames.push(&header[..split]);
        assert!(frames.next_frame().unwrap().is_none());
        frames.push(&header[split..]);
        assert_eq!(frames.next_frame().unwrap().unwrap().body, b"{}");
    }
}

proptest! {
    #[test]
    fn frames_never_panic_on_arbitrary_bytes_and_reconstruct_across_any_split(
        arbitrary in proptest::collection::vec(any::<u8>(), 0..256),
        bodies in proptest::collection::vec("[a-zA-Z0-9 _é中😀]{0,32}", 1..5),
        chunk_sizes in proptest::collection::vec(1usize..17usize, 1..32),
    ) {
        let mut probe = FrameDecoder::default();
        probe.push(&arbitrary);
        while let Ok(Some(_)) = probe.next_frame() {}

        let messages: Vec<Value> = bodies
            .iter()
            .map(|body| notification("test", json!(body)))
            .collect();
        let mut stream = Vec::new();
        for message in &messages {
            stream.extend_from_slice(&frame(message));
        }

        let expected: Vec<_> = messages
            .iter()
            .map(|message| message.to_string().into_bytes())
            .collect();

        let mut chunked = FrameDecoder::default();
        let mut actual = Vec::new();
        let mut pos = 0;
        let mut step = 0;
        while pos < stream.len() {
            let len = chunk_sizes[step % chunk_sizes.len()].min(stream.len() - pos);
            chunked.push(&stream[pos..pos + len]);
            pos += len;
            step += 1;
            while let Some(message) = chunked.next_frame().unwrap() {
                actual.push(message.body);
            }
        }
        prop_assert_eq!(actual, expected);
    }

    #[test]
    fn apply_changes_matches_plain_string_edit_in_every_encoding(
        lines in proptest::collection::vec("[a-z0-9 é中😀]{0,12}", 1..5),
        crlf in proptest::collection::vec(any::<bool>(), 4),
        start_line_raw in 0usize..5,
        start_col_raw in 0usize..16,
        end_line_raw in 0usize..5,
        end_col_raw in 0usize..16,
        replacement in "[a-z0-9 é中😀\\n]{0,12}",
    ) {
        let mut text = String::new();
        let mut line_starts = Vec::with_capacity(lines.len());
        for (idx, line) in lines.iter().enumerate() {
            line_starts.push(text.len());
            text.push_str(line);
            if idx + 1 < lines.len() {
                text.push_str(if crlf[idx] { "\r\n" } else { "\n" });
            }
        }

        let clamp = |l: usize, c: usize| -> (usize, usize) {
            let l = l % lines.len();
            let chars = lines[l].chars().count();
            let c = c % (chars + 1);
            (l, c)
        };
        let (mut sl, mut sc) = clamp(start_line_raw, start_col_raw);
        let (mut el, mut ec) = clamp(end_line_raw, end_col_raw);
        if (sl, sc) > (el, ec) {
            std::mem::swap(&mut sl, &mut el);
            std::mem::swap(&mut sc, &mut ec);
        }

        let byte_and_units = |line_idx: usize, char_col: usize, enc: Encoding| -> (usize, usize) {
            let line = &lines[line_idx];
            let mut byte = line_starts[line_idx];
            let mut units = 0;
            for ch in line.chars().take(char_col) {
                byte += ch.len_utf8();
                units += match enc {
                    Encoding::Utf8 => ch.len_utf8(),
                    Encoding::Utf16 => ch.len_utf16(),
                    Encoding::Utf32 => 1,
                };
            }
            (byte, units)
        };

        let (start_byte, _) = byte_and_units(sl, sc, Encoding::Utf8);
        let (end_byte, _) = byte_and_units(el, ec, Encoding::Utf8);
        let mut expected = text.clone();
        expected.replace_range(start_byte..end_byte, &replacement);

        for encoding in [Encoding::Utf8, Encoding::Utf16, Encoding::Utf32] {
            let (_, start_char) = byte_and_units(sl, sc, encoding);
            let (_, end_char) = byte_and_units(el, ec, encoding);
            let doc = json!({
                "uri": "file:///A.java",
                "languageId": "java",
                "version": 1,
                "text": text,
            });
            let params = json!({
                "textDocument": {"uri": "file:///A.java", "version": 2},
                "contentChanges": [{
                    "range": {
                        "start": {"line": sl, "character": start_char},
                        "end": {"line": el, "character": end_char},
                    },
                    "text": replacement,
                }],
            });
            let mut mirror = negotiated(encoding);
            mirror.record(&notification("textDocument/didOpen", json!({"textDocument": doc})));
            mirror.record(&notification("textDocument/didChange", params));
            let replay = mirror.replay();
            let doc = &replay[0]["params"]["textDocument"];
            prop_assert_eq!(doc["text"].as_str(), Some(expected.as_str()));
            prop_assert_eq!(doc["version"].as_i64(), Some(2));
        }
    }
}

#[test]
fn malformed_initialization_does_not_replace_valid_replay_state() {
    for params in [json!(false), json!("invalid"), json!([]), Value::Null] {
        let mut mirror = Mirror::default();
        mirror.record(&json!({"id":1,"method":"initialize","params":params}));
        mirror.record(&notification("$/setTrace", json!({"value":"verbose"})));
        assert!(mirror.initialize().is_none());
        mirror.answer(&json!({"id":1,"error":{"code":-32602}}));
        mirror.record(&json!({"id":2,"method":"initialize","params":{"trace":"off"}}));
        assert!(mirror.initializing(&json!(2)));
        mirror.record(&notification("$/setTrace", json!({"value":"verbose"})));
        assert_eq!(mirror.initialize().unwrap()["params"]["trace"], "verbose");
    }
}

#[test]
fn malformed_incremental_batch_preserves_text_and_version() {
    for invalid in [
        json!({"range":{"start":{"line":-1,"character":0},"end":{"line":0,"character":1}},"text":"X"}),
        json!({"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":2147483648u64}},"text":"X"}),
        json!({"range":{"start":{"line":0,"character":"0"},"end":{"line":0,"character":1}},"text":"X"}),
        json!({"range":{"start":{"line":0,"character":0}},"text":"X"}),
        json!({"text":null}),
    ] {
        let mut mirror = Mirror::default();
        mirror.record(&notification("textDocument/didOpen", json!({"textDocument":{"uri":"file:///A.kt","languageId":"kotlin","version":1,"text":"old"}})));
        mirror.record(&notification("textDocument/didChange", json!({"textDocument":{"uri":"file:///A.kt","version":2},"contentChanges":[{"text":"partial"},invalid]})));
        let replay = mirror.replay();
        assert_eq!(replay[0]["params"]["textDocument"]["text"], "old");
        assert_eq!(replay[0]["params"]["textDocument"]["version"], 1);
        mirror.record(&notification("textDocument/didChange", json!({"textDocument":{"uri":"file:///A.kt","version":2},"contentChanges":[{"text":"new"}]})));
        let replay = mirror.replay();
        assert_eq!(replay[0]["params"]["textDocument"]["text"], "new");
        assert_eq!(replay[0]["params"]["textDocument"]["version"], 2);
    }
}

#[test]
fn rejected_initialization_allows_retry_and_refresh_requires_boolean_true() {
    let mut mirror = Mirror::default();
    mirror.record(&json!({"id":"first","method":"initialize","params":{"rootUri":"file:///old"}}));
    mirror.answer(&json!({"id":"other","error":{"code":-32602}}));
    assert!(mirror.initializing(&json!("first")));
    mirror.answer(&json!({"id":"first","error":{"code":-32602}}));
    assert!(mirror.initialize().is_none());
    assert!(!mirror.initialize_answered());
    mirror.record(&json!({"id":"second","method":"initialize","params": {
        "capabilities":{"workspace":{"diagnostics":{"refreshSupport":true},"semanticTokens":{"refreshSupport":"true"},"inlayHint":{"refreshSupport":true}}}
    }}));
    assert_eq!(
        mirror.refresh_methods().collect::<Vec<_>>(),
        [
            "workspace/diagnostic/refresh",
            "workspace/inlayHint/refresh"
        ]
    );
    mirror.answer(&json!({"id":"second","result":{}}));
    assert!(mirror.initialize_answered());
    assert!(!mirror.initializing(&json!("second")));
    assert!(!mirror.closing());
    mirror.record(&json!({"method":"shutdown","id":3}));
    assert!(mirror.closing());
}
