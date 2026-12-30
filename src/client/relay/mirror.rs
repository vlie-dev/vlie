// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor-owned state that survives the daemon connection.

use std::collections::BTreeMap;
use std::io;

use serde_json::{Value, json};

/// Buffers partial frames until a complete wire message is available.
#[derive(Default)]
pub(super) struct Frames {
    bytes: Vec<u8>,
}

/// The envelope of an LSP message. Raw values skip nested JSON without
/// constructing a recursive tree or imposing the Value recursion limit.
#[derive(serde::Deserialize)]
pub(super) struct Envelope<'a> {
    jsonrpc: String,
    /// An absent method identifies a response.
    pub(super) method: Option<String>,
    #[serde(borrow, default, deserialize_with = "present_raw")]
    id: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default, deserialize_with = "present_raw")]
    /// Untouched request or notification parameters.
    pub(super) params: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default, deserialize_with = "present_raw")]
    /// Untouched successful-response payload.
    pub(super) result: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default, deserialize_with = "present_raw")]
    /// Untouched error-response payload.
    pub(super) error: Option<&'a serde_json::value::RawValue>,
}

fn present_raw<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<&'de serde_json::value::RawValue>, D::Error> {
    serde::Deserialize::deserialize(deserializer).map(Some)
}

impl Envelope<'_> {
    /// Decode the small JSON-RPC identifier, preserving its value.
    pub(super) fn id(&self) -> io::Result<Option<Value>> {
        self.id
            .map(|id| serde_json::from_str(id.get()).map_err(io::Error::other))
            .transpose()
    }
}

/// Owns the exact frame, including its original headers and body.
#[derive(Debug)]
pub(super) struct WireMessage {
    bytes: Vec<u8>,
    body_start: usize,
}

impl WireMessage {
    /// Read the shallow envelope without decoding the nested values.
    pub(super) fn envelope(&self) -> io::Result<Envelope<'_>> {
        let envelope: Envelope<'_> = serde_json::from_slice(&self.bytes[self.body_start..])?;
        if envelope.jsonrpc != "2.0" {
            return Err(io::Error::other("invalid LSP JSON-RPC version"));
        }
        Ok(envelope)
    }

    /// Deserialize only the select messages whose contents the bridge owns.
    pub(super) fn value(&self) -> io::Result<Value> {
        Ok(serde_json::from_slice(&self.bytes[self.body_start..])?)
    }

    /// Forward the frame unchanged.
    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Rewrite just the top-level ID, keeping every other JSON byte intact.
    pub(super) fn with_id(&self, replacement: &Value) -> io::Result<Vec<u8>> {
        let envelope = self.envelope()?;
        let id = envelope
            .id
            .ok_or_else(|| io::Error::other("missing request ID"))?
            .get();
        // RawValue borrows its original JSON substring from the frame.
        let start = id.as_ptr() as usize - self.bytes.as_ptr() as usize;
        let end = start + id.len();
        let replacement = replacement.to_string();
        let mut body = Vec::new();
        body.extend_from_slice(&self.bytes[self.body_start..start]);
        body.extend_from_slice(replacement.as_bytes());
        body.extend_from_slice(&self.bytes[end..]);
        let headers =
            std::str::from_utf8(&self.bytes[..self.body_start - 4]).map_err(io::Error::other)?;
        let mut bytes = Vec::new();
        for header in headers.split("\r\n") {
            let (name, _) = header
                .split_once(": ")
                .ok_or_else(|| io::Error::other("invalid LSP frame header"))?;
            if name.eq_ignore_ascii_case("Content-Length") {
                bytes.extend_from_slice(format!("{name}: {}\r\n", body.len()).as_bytes());
            } else {
                bytes.extend_from_slice(header.as_bytes());
                bytes.extend_from_slice(b"\r\n");
            }
        }
        bytes.extend_from_slice(b"\r\n");
        bytes.extend_from_slice(&body);
        Ok(bytes)
    }
}

impl Frames {
    /// Append the next transport chunk.
    pub(super) fn extend(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// Extract one complete frame, retaining any unfinished frame.
    pub(super) fn next(&mut self) -> io::Result<Option<WireMessage>> {
        let Some(end) = self.bytes.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
            return Ok(None);
        };
        let headers = std::str::from_utf8(&self.bytes[..end]).map_err(io::Error::other)?;
        let mut length = None;
        for header in headers.split("\r\n") {
            let (name, value) = header
                .split_once(": ")
                .ok_or_else(|| io::Error::other("invalid LSP frame header"))?;
            if name.eq_ignore_ascii_case("Content-Length") {
                if length.is_some() {
                    return Err(io::Error::other("duplicate LSP content length"));
                }
                length = Some(value.parse::<usize>().map_err(io::Error::other)?);
            }
        }
        let length = length.ok_or_else(|| io::Error::other("missing LSP content length"))?;
        let start = end + 4;
        let end = start
            .checked_add(length)
            .ok_or_else(|| io::Error::other("invalid LSP length"))?;
        if self.bytes.len() < end {
            return Ok(None);
        }
        let bytes = self.bytes.drain(..end).collect();
        Ok(Some(WireMessage {
            bytes,
            body_start: start,
        }))
    }
}

/// Frame JSON bytes for the LSP stream.
pub(super) fn frame_bytes(body: &[u8]) -> Vec<u8> {
    let mut bytes = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

/// Frame a JSON message for the LSP stream.
pub(super) fn frame(message: &Value) -> Vec<u8> {
    frame_bytes(message.to_string().as_bytes())
}

/// Build a notification with its owned parameters.
pub(super) fn notification(method: &str, params: Value) -> Value {
    let mut message = json!({"jsonrpc":"2.0","method":method});
    message["params"] = params;
    message
}

#[derive(Default)]
/// State owned by the editor rather than one daemon call.
pub(super) struct Mirror {
    /// Original initialization request.
    pub(super) initialize: Option<Value>,
    /// The editor completed initialization.
    pub(super) initialized: Option<Value>,
    /// Whether the editor received an initialization result.
    pub(super) initialize_answered: bool,
    /// The editor requested shutdown or exit.
    pub(super) closing: bool,
    encoding: Encoding,
    documents: BTreeMap<String, Value>,
    initial_folders: Vec<Value>,
    folders: Vec<Value>,
    configuration: Option<Value>,
    pending: Vec<Value>,
}

impl Mirror {
    /// Record a complete editor message before forwarding any of its bytes.
    pub(super) fn record(&mut self, message: &Value) {
        if let (Some(_), Some(id)) = (message.get("method"), message.get("id")) {
            self.pending.push(id.clone());
        }
        let params = &message["params"];
        let document = &params["textDocument"];
        let uri = document["uri"].as_str();
        match message["method"].as_str() {
            Some("initialize") if self.initialize.is_none() => {
                self.initialize = Some(message.clone());
                self.initial_folders = initial_folders(params);
                self.folders.clone_from(&self.initial_folders);
            }
            Some("initialized") => self.initialized = Some(message.clone()),
            Some("$/setTrace") => {
                if let Some(initialize) = &mut self.initialize
                    && matches!(
                        params["value"].as_str(),
                        Some("off" | "messages" | "verbose")
                    )
                {
                    initialize["params"]["trace"] = params["value"].clone();
                }
            }
            Some("shutdown" | "exit") => self.closing = true,
            Some("textDocument/didOpen") => {
                if let Some(uri) = uri
                    && document["text"].is_string()
                    && document["languageId"].is_string()
                    && document["version"]
                        .as_i64()
                        .is_some_and(|version| i32::try_from(version).is_ok())
                {
                    self.documents.insert(uri.to_owned(), document.clone());
                }
            }
            Some("textDocument/didChange") => {
                if let Some(open) = uri.and_then(|uri| self.documents.get_mut(uri)) {
                    apply_changes(open, params, self.encoding);
                }
            }
            Some("textDocument/didClose") => {
                if let Some(uri) = uri {
                    self.documents.remove(uri);
                }
            }
            Some("workspace/didChangeWorkspaceFolders") => {
                let event = &params["event"];
                for folder in event["removed"].as_array().into_iter().flatten() {
                    if let Some(uri) = folder["uri"].as_str() {
                        self.folders.retain(|active| active["uri"] != uri);
                    }
                }
                for folder in event["added"].as_array().into_iter().flatten() {
                    if let Some(uri) = folder["uri"].as_str()
                        && folder["name"].is_string()
                        && !self.folders.iter().any(|active| active["uri"] == uri)
                    {
                        self.folders.push(folder.clone());
                    }
                }
            }
            Some("workspace/didChangeConfiguration") => self.configuration = Some(message.clone()),
            _ => {}
        }
    }

    /// Whether this response is the original initialization result.
    pub(super) fn initializing(&self, id: &Value) -> bool {
        !self.initialize_answered
            && self
                .initialize
                .as_ref()
                .and_then(|initialize| initialize.get("id"))
                == Some(id)
    }

    /// Retire an answered request and learn the negotiated encoding.
    pub(super) fn answer(&mut self, message: &Value) {
        if message.get("method").is_some() {
            return;
        }
        if let Some(id) = message.get("id") {
            self.pending.retain(|pending| pending != id);
            if self
                .initialize
                .as_ref()
                .and_then(|initialize| initialize.get("id"))
                == Some(id)
                && !self.initialize_answered
                && message.get("result").is_some()
            {
                self.initialize_answered = true;
                self.encoding = match message["result"]["capabilities"]["positionEncoding"].as_str()
                {
                    Some("utf-8") => Encoding::Utf8,
                    Some("utf-32") => Encoding::Utf32,
                    _ => Encoding::Utf16,
                };
            }
        }
    }

    /// End every outstanding editor request exactly once.
    pub(super) fn cancel_pending(&mut self) -> Vec<Value> {
        self.pending
            .drain(..)
            .map(|id| {
                json!({"jsonrpc":"2.0","id":id,
            "error":{"code":-32801,"message":"The daemon connection was lost"}})
            })
            .collect()
    }

    /// Refresh methods supported by the editor.
    pub(super) fn refresh_methods(&self) -> impl Iterator<Item = &'static str> + '_ {
        let capabilities = self
            .initialize
            .as_ref()
            .map(|message| &message["params"]["capabilities"]["workspace"]);
        [
            ("diagnostics", "workspace/diagnostic/refresh"),
            ("semanticTokens", "workspace/semanticTokens/refresh"),
            ("inlayHint", "workspace/inlayHint/refresh"),
        ]
        .into_iter()
        .filter_map(move |(feature, method)| {
            (capabilities?[feature]["refreshSupport"] == true).then_some(method)
        })
    }

    /// Keep the longest prefix of the current folders obtainable by removing
    /// initial folders. The server appends the remaining additions in order.
    fn folder_changes(&self) -> (&[Value], Vec<&Value>) {
        let mut initial = self.initial_folders.iter();
        let kept = self
            .folders
            .iter()
            .take_while(|folder| initial.any(|original| original["uri"] == folder["uri"]))
            .count();
        let removed = self
            .initial_folders
            .iter()
            .filter(|original| {
                !self.folders[..kept]
                    .iter()
                    .any(|folder| folder["uri"] == original["uri"])
            })
            .collect();
        (&self.folders[kept..], removed)
    }

    /// Restore the editor state after the replacement answers initialize.
    pub(super) fn replay(&self) -> Vec<Value> {
        let mut messages: Vec<_> = self.initialized.iter().cloned().collect();
        let (added, removed) = self.folder_changes();
        if !added.is_empty() || !removed.is_empty() {
            messages.push(notification(
                "workspace/didChangeWorkspaceFolders",
                json!({"event":{
                    "added":added,"removed":removed
                }}),
            ));
        }
        messages.extend(self.configuration.iter().cloned());
        messages.extend(self.documents.values().map(|document| {
            notification("textDocument/didOpen", json!({"textDocument":document}))
        }));
        messages
    }
}

fn initial_folders(params: &Value) -> Vec<Value> {
    if let Some(folders) = params["workspaceFolders"].as_array()
        && !folders.is_empty()
    {
        return folders.clone();
    }
    params["rootUri"]
        .as_str()
        .map(|uri| json!({"uri":uri,"name":uri}))
        .into_iter()
        .collect()
}

#[derive(Clone, Copy, Default)]
enum Encoding {
    Utf8,
    #[default]
    Utf16,
    Utf32,
}

// The bridge has no dependency on the engine. Resolve LSP code units in the
// mirrored text, clamping positions to line ends and character boundaries.
fn offset(text: &str, position: &Value, encoding: Encoding) -> Option<usize> {
    let line = usize::try_from(position["line"].as_u64()?).ok()?;
    let character = usize::try_from(position["character"].as_u64()?).ok()?;
    let mut breaks = text
        .match_indices(['\r', '\n'])
        .filter(|(index, ch)| *ch == "\n" || text.as_bytes().get(index + 1) != Some(&b'\n'));
    let start = if line == 0 {
        0
    } else {
        let Some((index, _)) = breaks.nth(line - 1) else {
            return Some(text.len());
        };
        index + 1
    };
    let line = text[start..].split(['\r', '\n']).next()?;
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        units += match encoding {
            Encoding::Utf8 => ch.len_utf8(),
            Encoding::Utf16 => ch.len_utf16(),
            Encoding::Utf32 => 1,
        };
        if units > character {
            return Some(start + byte);
        }
    }
    Some(start + line.len())
}

fn apply_changes(document: &mut Value, params: &Value, encoding: Encoding) {
    let Some(version) = params["textDocument"]["version"]
        .as_i64()
        .and_then(|version| i32::try_from(version).ok())
    else {
        return;
    };
    if document["version"]
        .as_i64()
        .is_none_or(|current| i64::from(version) <= current)
    {
        return;
    }
    let Some(mut text) = document["text"].as_str().map(str::to_owned) else {
        return;
    };
    let Some(changes) = params["contentChanges"].as_array() else {
        return;
    };
    for change in changes {
        let Some(inserted) = change["text"].as_str() else {
            return;
        };
        if let Some(range) = change.get("range").filter(|range| !range.is_null()) {
            let Some(start) = offset(&text, &range["start"], encoding) else {
                return;
            };
            let Some(end) = offset(&text, &range["end"], encoding) else {
                return;
            };
            text.replace_range(start..end.max(start), inserted);
        } else {
            text = inserted.to_owned();
        }
    }
    document["text"] = json!(text);
    document["version"] = json!(version);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn edits_use_negotiated_code_units_and_latest_version() {
        for (encoding, start, end) in [
            (Encoding::Utf8, 4, 5),
            (Encoding::Utf16, 2, 3),
            (Encoding::Utf32, 1, 2),
        ] {
            let mut mirror = Mirror {
                encoding,
                ..Mirror::default()
            };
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
        for id in [json!(17), json!("hover"), json!("finished")] {
            mirror.record(&json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover"}));
        }
        mirror.answer(&json!({"jsonrpc":"2.0","id":"finished","result":null}));
        let rejected = mirror.cancel_pending();
        assert_eq!(rejected.len(), 2);
        assert_eq!(rejected[0]["id"], 17);
        assert_eq!(rejected[1]["id"], "hover");
        assert!(
            rejected
                .iter()
                .all(|message| message["error"]["code"] == -32801)
        );
        assert!(mirror.cancel_pending().is_empty());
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

    #[test]
    fn frames_survive_arbitrary_chunk_boundaries() {
        let message = notification("test", json!("😀"));
        let bytes = frame(&message);
        let mut frames = Frames::default();
        for byte in &bytes[..bytes.len() - 1] {
            frames.extend(&[*byte]);
            assert!(frames.next().unwrap().is_none());
        }
        frames.extend(&bytes[bytes.len() - 1..]);
        frames.extend(&bytes);
        assert_eq!(frames.next().unwrap().unwrap().into_bytes(), bytes);
        assert_eq!(frames.next().unwrap().unwrap().value().unwrap(), message);
        assert!(frames.next().unwrap().is_none());
    }
    #[test]
    fn trace_null_range_and_refresh_capabilities_are_mirrored() {
        let mut mirror = Mirror::default();
        mirror.record(&json!({"id":1,"method":"initialize","params":{"trace":"off","capabilities":{"workspace":{"semanticTokens":{"refreshSupport":true}}}}}));
        mirror.record(&notification("$/setTrace", json!({"value":"verbose"})));
        assert_eq!(
            mirror.initialize.as_ref().unwrap()["params"]["trace"],
            "verbose"
        );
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
        let body = format!(
            r#"{{ "jsonrpc":"2.0", "id":7, "method":"workspace/test", "params":{nested} }}"#
        );
        let bytes = frame_bytes(body.as_bytes());
        let mut frames = Frames::default();
        frames.extend(&bytes);
        let message = frames.next().unwrap().unwrap();
        assert_eq!(message.envelope().unwrap().id().unwrap(), Some(json!(7)));
        assert_eq!(
            message.with_id(&json!("replacement")).unwrap(),
            frame_bytes(
                body.replacen("\"id\":7", "\"id\":\"replacement\"", 1)
                    .as_bytes()
            )
        );
        assert_eq!(message.into_bytes(), bytes);
    }

    #[test]
    fn malformed_frames_are_rejected() {
        for bad in [
            b"Content-Type: application/vscode-jsonrpc\r\n\r\n{}".as_slice(),
            b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
            b"Content-Length: nope\r\n\r\n{}".as_slice(),
            b"Content-Length: 18446744073709551615\r\n\r\n{}".as_slice(),
            b"BadHeader\r\n\r\n{}".as_slice(),
        ] {
            let mut frames = Frames::default();
            frames.extend(bad);
            assert!(frames.next().is_err(), "{bad:?}");
        }
    }

    proptest! {
        #[test]
        fn frames_never_panic_on_arbitrary_bytes_and_reconstruct_across_any_split(
            arbitrary in proptest::collection::vec(any::<u8>(), 0..256),
            bodies in proptest::collection::vec("[a-zA-Z0-9 _é中😀]{0,32}", 1..5),
            chunk_sizes in proptest::collection::vec(1usize..17usize, 1..32),
        ) {
            let mut probe = Frames::default();
            probe.extend(&arbitrary);
            while let Ok(Some(_)) = probe.next() {}

            let messages: Vec<Value> = bodies
                .iter()
                .map(|body| notification("test", json!(body)))
                .collect();
            let mut stream = Vec::new();
            for message in &messages {
                stream.extend_from_slice(&frame(message));
            }

            let mut whole = Frames::default();
            whole.extend(&stream);
            let mut expected = Vec::new();
            while let Some(msg) = whole.next().unwrap() {
                expected.push(msg.into_bytes());
            }

            let mut chunked = Frames::default();
            let mut actual = Vec::new();
            let mut pos = 0;
            let mut step = 0;
            while pos < stream.len() {
                let len = chunk_sizes[step % chunk_sizes.len()].min(stream.len() - pos);
                chunked.extend(&stream[pos..pos + len]);
                pos += len;
                step += 1;
                while let Some(msg) = chunked.next().unwrap() {
                    actual.push(msg.into_bytes());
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
                let mut doc = json!({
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
                apply_changes(&mut doc, &params, encoding);
                prop_assert_eq!(doc["text"].as_str(), Some(expected.as_str()));
                prop_assert_eq!(doc["version"].as_i64(), Some(2));
            }
        }
    }
}
