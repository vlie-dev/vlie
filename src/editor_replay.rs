// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor-owned state that survives the daemon connection.

use std::collections::{BTreeMap, VecDeque};

use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value, json};
use vlie_ipc::jsonrpc::{Frame, Id, encode};

/// The frame around `message` with only its ID rewritten, which `envelope_id` was read from. Every
/// other JSON byte stays as it is, however deeply the payloads nest.
pub fn with_id(message: &Frame, envelope_id: Id<'_>, replacement: &Value) -> Vec<u8> {
    let id = envelope_id.raw();
    // The ID borrows its text from the message.
    let start = id.as_ptr() as usize - message.body.as_ptr() as usize;
    let mut body = message.body[..start].to_vec();
    body.extend_from_slice(replacement.to_string().as_bytes());
    body.extend_from_slice(&message.body[start + id.len()..]);
    encode(&body)
}

/// Frame a JSON message for the LSP stream.
pub fn frame(message: &Value) -> Vec<u8> {
    encode(message.to_string().as_bytes())
}

/// Build a notification with its owned parameters.
fn notification(method: &str, params: Value) -> Value {
    let mut message = json!({"jsonrpc":"2.0","method":method});
    message["params"] = params;
    message
}

/// Active JSON-RPC identifiers, retired once in their activation order.
#[derive(Default)]
pub struct ActiveIds {
    ids: FxHashMap<Value, VecDeque<u64>>,
    next: u64,
}

impl ActiveIds {
    /// Activate an identifier once until removed or drained.
    pub fn insert(&mut self, id: &Value) {
        if !self.ids.contains_key(id) {
            self.push(id.clone());
        }
    }

    /// Track every request occurrence, including an ID repeated in flight.
    pub fn push(&mut self, id: Value) {
        self.ids.entry(id).or_default().push_back(self.next);
        self.next += 1;
    }

    /// Retire the oldest answered request or an ended progress token.
    pub fn remove(&mut self, id: &Value) {
        if let Some(active) = self.ids.get_mut(id) {
            active.pop_front();
            if active.is_empty() {
                self.ids.remove(id);
            }
        }
        if self.ids.is_empty() {
            self.next = 0;
        }
    }

    /// Retire the remaining identifiers in activation order.
    pub fn drain(&mut self) -> impl Iterator<Item = Value> + use<> {
        // Only disconnect needs ordering; ordinary replies and progress
        // updates use indexed membership.
        let mut ordered: Vec<_> = self
            .ids
            .drain()
            .flat_map(|(id, sequences)| {
                sequences
                    .into_iter()
                    .map(move |sequence| (id.clone(), sequence))
            })
            .collect();
        ordered.sort_unstable_by_key(|(_, sequence)| *sequence);
        self.next = 0;
        ordered.into_iter().map(|(id, _)| id)
    }
}

#[derive(Default)]
/// State owned by the editor rather than one daemon call.
pub struct Mirror {
    /// Original initialization request.
    initialize: Option<Value>,
    /// The editor completed initialization.
    initialized: Option<Value>,
    /// Whether the editor received an initialization result.
    initialize_answered: bool,
    /// The editor requested shutdown or exit.
    closing: bool,
    encoding: Encoding,
    documents: BTreeMap<String, Value>,
    initial_folders: Vec<Value>,
    folders: Vec<Value>,
    configuration: Option<Value>,
    pending: ActiveIds,
    #[cfg(feature = "test-utils")]
    folder_checks: std::cell::Cell<usize>,
}

impl Mirror {
    /// Original initialization request to send to a replacement daemon.
    pub fn initialize(&self) -> Option<&Value> {
        self.initialize.as_ref()
    }

    /// Whether the editor completed initialization.
    pub fn initialized(&self) -> bool {
        self.initialized.is_some()
    }

    /// Whether the original initialization received a successful reply.
    pub fn initialize_answered(&self) -> bool {
        self.initialize_answered
    }

    /// Whether the editor requested shutdown or exit.
    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Number of initial folder membership checks performed by replay.
    #[cfg(feature = "test-utils")]
    pub fn folder_checks(&self) -> usize {
        self.folder_checks.get()
    }

    /// Record a complete editor message before forwarding any of its bytes.
    pub fn record(&mut self, message: &Value) {
        if let (Some(_), Some(id)) = (message.get("method"), message.get("id")) {
            self.await_answer(id.clone());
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
                let removed: FxHashSet<_> = event["removed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|folder| folder["uri"].as_str())
                    .collect();
                self.folders.retain(|folder| {
                    folder["uri"]
                        .as_str()
                        .is_none_or(|uri| !removed.contains(uri))
                });
                let mut active: FxHashSet<_> = self
                    .folders
                    .iter()
                    .filter_map(|folder| folder["uri"].as_str())
                    .collect();
                let added: Vec<_> = event["added"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|&folder| {
                        folder["name"].is_string()
                            && folder["uri"].as_str().is_some_and(|uri| active.insert(uri))
                    })
                    .cloned()
                    .collect();
                self.folders.extend(added);
            }
            Some("workspace/didChangeConfiguration") => self.configuration = Some(message.clone()),
            _ => {}
        }
    }

    /// Expect an answer to the editor's request `id`.
    pub fn await_answer(&mut self, id: Value) {
        self.pending.push(id);
    }

    /// Whether this response is the original initialization result.
    pub fn initializing(&self, id: &Value) -> bool {
        !self.initialize_answered
            && self
                .initialize
                .as_ref()
                .and_then(|initialize| initialize.get("id"))
                == Some(id)
    }

    /// Retire an answered request and learn the negotiated encoding. A refused
    /// initialization is forgotten, because the editor can send another.
    pub fn answer(&mut self, message: &Value) {
        if message.get("method").is_some() {
            return;
        }
        if let Some(id) = message.get("id") {
            self.pending.remove(id);
            if !self.initializing(id) {
                return;
            }
            if message.get("error").is_some_and(|error| !error.is_null()) {
                self.initialize = None;
                self.initial_folders.clear();
                self.folders.clear();
            } else if message.get("result").is_some() {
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
    pub fn cancel_pending(&mut self) -> Vec<Value> {
        self.pending
            .drain()
            .map(|id| {
                json!({"jsonrpc":"2.0","id":id,
            "error":{"code":-32801,"message":"The daemon connection was lost"}})
            })
            .collect()
    }

    /// Refresh methods supported by the editor.
    pub fn refresh_methods(&self) -> impl Iterator<Item = &'static str> + '_ {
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
        let kept_uris: FxHashSet<_> = self.folders[..kept]
            .iter()
            .map(|folder| &folder["uri"])
            .collect();
        let removed = self
            .initial_folders
            .iter()
            .filter(|original| {
                #[cfg(feature = "test-utils")]
                self.folder_checks.set(self.folder_checks.get() + 1);
                !kept_uris.contains(&original["uri"])
            })
            .collect();
        (&self.folders[kept..], removed)
    }

    /// Restore the editor state after the replacement answers initialize.
    pub fn replay(&self) -> Vec<Value> {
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
    // The server drops a change with a number outside the range of LSP's `uinteger`.
    let coordinate = |name| {
        let number = position[name]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())?;
        usize::try_from(number).ok()
    };
    let line = coordinate("line")?;
    let character = coordinate("character")?;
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
