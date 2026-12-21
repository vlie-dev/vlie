// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Groups M, O, P and Q: cancellation and concurrency, the long session,
//! broken code and file-system events (ADR-0488 steps 6 and 7).
//!
//! This module holds what the four groups share: an editor-side copy of a
//! document that sends each edit in the sync kind the server advertises, a
//! set of requests kept in flight, and the waits for a passing answer.

mod broken;
mod concurrency;

mod files;
mod soak;

pub(crate) use concurrency::before_indexed;
pub(crate) use files::unwatched_discovery;

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};

use crate::bench::servers::Plan;
use crate::bench::servers::catalog::{self, Spec};
use crate::bench::servers::judge;
use crate::bench::servers::outcome::Outcome;
use crate::bench::servers::session::{REQUEST_TIMEOUT, Session, file_uri};
use crate::facts::schema::Pos;
use crate::lsp_client::{Client, Response, WaitError};

/// Run group `group`'s scenarios.
pub(super) fn run(group: char, session: &mut Session<'_>, plan: &Plan) {
    match group {
        'M' => concurrency::run(session, plan),
        'O' => soak::run(session),
        'P' => broken::run(session, plan),
        'Q' => files::run(session),
        _ => {}
    }
}

/// The round a scenario run once per session records under: it has no
/// repeat to set a first round apart from, so its samples are the figure.
const ONCE: usize = 1;

/// The gap between two probes of a wait for a passing answer.
const POLL: Duration = Duration::from_millis(50);

/// The catalog entry `id`, or `None` after recording `not offered` when the
/// server lacks the capability the entry names.
fn offered(session: &mut Session<'_>, id: &str) -> Option<&'static Spec> {
    let spec = catalog::find(id)?;
    if let Some(capability) = spec.capability
        && !session.offers(capability)
    {
        session.record(spec, spec.title, ONCE, (Outcome::NotOffered, None));
        return None;
    }
    Some(spec)
}

/// An LSP position.
fn position(at: Pos) -> Value {
    json!({"line": at.0, "character": at.1})
}

/// A request's params for `uri` at `at`.
fn at_position(uri: &str, at: Pos) -> Value {
    json!({"textDocument": {"uri": uri}, "position": position(at)})
}

/// The byte offset of the LSP position `at`, UTF-16 columns, in `text`,
/// clamped to the end of its line and of the text.
fn offset(text: &str, at: Pos) -> usize {
    let mut start = 0;
    for _ in 0..at.0 {
        match text[start..].find('\n') {
            Some(newline) => start += newline + 1,
            None => return text.len(),
        }
    }
    let mut units = 0;
    for (i, c) in text[start..].char_indices() {
        if units >= at.1 as usize || c == '\n' {
            return start + i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The LSP position, UTF-16 columns, of byte offset `at` in `text`.
fn position_of(text: &str, at: usize) -> Pos {
    let before = &text[..at];
    let line = before.matches('\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |n| n + 1);
    let column = text[line_start..at].encode_utf16().count() as u32;
    Pos(line, column)
}

/// Whether the server takes only whole-document changes.
fn full_sync(capabilities: &Value) -> bool {
    let sync = &capabilities["textDocumentSync"];
    sync.as_u64().or_else(|| sync["change"].as_u64()) == Some(1)
}

/// An open document as the editor holds it, so each edit can go out as a
/// range or as the whole text.
struct Doc {
    uri: String,
    text: String,
    original: String,
}

impl Doc {
    /// Open `path` with its disk text, or set an open document back to it.
    fn open(session: &mut Session<'_>, path: &Path) -> Result<Doc> {
        let text = std::fs::read_to_string(path)?;
        let uri = file_uri(path);
        if session.client.version(&uri).is_some() {
            session.client.change(&uri, json!([{"text": text}]))?;
        } else {
            session.client.open(&uri, "java", &text)?;
        }
        Ok(Doc {
            uri,
            original: text.clone(),
            text,
        })
    }

    /// Open `text` as a document at `path` that exists only in the editor,
    /// and return it with the instant `didOpen` went out.
    fn open_unsaved(session: &mut Session<'_>, path: &Path, text: &str) -> Result<(Doc, Instant)> {
        let uri = file_uri(path);
        let opened = session.client.open(&uri, "java", text)?;
        let doc = Doc {
            uri,
            text: text.to_string(),
            original: text.to_string(),
        };
        Ok((doc, opened))
    }

    /// Replace `start..end` with `insert`, and return the instant the
    /// change went out.
    fn edit(
        &mut self,
        session: &mut Session<'_>,
        start: Pos,
        end: Pos,
        insert: &str,
    ) -> Result<Instant> {
        let range = offset(&self.text, start)..offset(&self.text, end);
        self.text.replace_range(range, insert);
        let change = if full_sync(&session.capabilities) {
            json!([{"text": self.text}])
        } else {
            json!([{"range": {"start": position(start), "end": position(end)}, "text": insert}])
        };
        session.client.change(&self.uri, change)
    }

    /// Send the text the document was opened with back to the server.
    fn restore(&mut self, session: &mut Session<'_>) -> Result<Instant> {
        self.text.clone_from(&self.original);
        session
            .client
            .change(&self.uri, json!([{"text": self.original}]))
    }
}

/// Requests sent and not yet answered, each with what its sender needs to
/// judge it.
struct InFlight<T> {
    waiting: Vec<(i64, Instant, T)>,
}

impl<T> InFlight<T> {
    fn new() -> Self {
        Self {
            waiting: Vec::new(),
        }
    }

    /// Send `method` and keep it in flight under `tag`.
    fn send(&mut self, client: &mut Client, method: &str, params: Value, tag: T) -> Result<()> {
        let id = client.send_request(method, params)?;
        self.waiting
            .push((id, Instant::now() + REQUEST_TIMEOUT, tag));
        Ok(())
    }

    /// Every request that was answered, timed out or lost its server so
    /// far, without waiting. Filing what arrived also answers the server's
    /// own requests.
    fn harvest(&mut self, client: &mut Client) -> Vec<(T, Result<Response>)> {
        let mut done = Vec::new();
        let mut kept = Vec::new();
        for (id, deadline, tag) in self.waiting.drain(..) {
            match client.wait_response(id, Duration::ZERO) {
                Err(e)
                    if e.downcast_ref::<WaitError>() == Some(&WaitError::Timeout)
                        && Instant::now() < deadline =>
                {
                    kept.push((id, deadline, tag));
                }
                answer => done.push((tag, answer)),
            }
        }
        self.waiting = kept;
        done
    }

    /// Wait for every request still in flight, each up to its deadline.
    fn drain(&mut self, client: &mut Client) -> Vec<(T, Result<Response>)> {
        self.waiting
            .drain(..)
            .map(|(id, deadline, tag)| {
                let left = deadline.saturating_duration_since(Instant::now());
                (tag, client.wait_response(id, left))
            })
            .collect()
    }
}

/// Send `method` every [`POLL`] from now until an answer passes `check`, and
/// return that answer's first-byte instant; `timeout` once `limit` has
/// passed since `since`.
fn poll_until(
    session: &mut Session<'_>,
    since: Instant,
    limit: Duration,
    method: &str,
    params: &Value,
    check: impl Fn(&Value) -> bool,
) -> Result<Instant, Outcome> {
    let deadline = since + limit;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match session.client.request(method, params.clone(), left) {
            Ok(r) if r.result.as_ref().is_ok_and(&check) => return Ok(r.first),
            Ok(_) => {}
            Err(e) => return Err(judge::failure(&e)),
        }
        if Instant::now() > deadline {
            return Err(Outcome::Timeout);
        }
        std::thread::sleep(POLL);
    }
}

/// The first diagnostics for `uri` reported after `since` that `ready`
/// accepts, with the instant their first byte arrived: pulled every
/// [`POLL`] where the server offers pull, else pushed; `timeout` once
/// `limit` has passed since `since`.
fn diagnostics_after(
    session: &mut Session<'_>,
    uri: &str,
    since: Instant,
    limit: Duration,
    ready: impl Fn(&Value) -> bool,
) -> Result<(Instant, Value), Outcome> {
    let deadline = since + limit;
    if session.offers("diagnosticProvider") {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let params = json!({"textDocument": {"uri": uri}});
            match session
                .client
                .request("textDocument/diagnostic", params, left)
            {
                Ok(r) => {
                    if let Ok(answer) = r.result
                        && ready(&answer)
                    {
                        return Ok((r.first, answer));
                    }
                }
                Err(e) => return Err(judge::failure(&e)),
            }
            if Instant::now() > deadline {
                return Err(Outcome::Timeout);
            }
            std::thread::sleep(POLL);
        }
    }
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = session.client.wait_notification(left, |m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri
        });
        match message {
            Ok(m) if m.first >= since && ready(&m.value["params"]) => {
                return Ok((m.first, m.value["params"].clone()));
            }
            Ok(_) => {}
            Err(e) => return Err(judge::failure(&e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_counts_utf16_columns_and_clamps_to_the_line() {
        let text = "ab\nx\u{1F600}y\nz";
        assert_eq!(offset(text, Pos(0, 1)), 1);
        assert_eq!(offset(text, Pos(1, 3)), 3 + 1 + 4);
        assert_eq!(offset(text, Pos(0, 9)), 2);
        assert_eq!(offset(text, Pos(9, 0)), text.len());
        assert_eq!(position_of(text, 3 + 1 + 4), Pos(1, 3));
    }

    #[test]
    fn whole_document_sync_is_told_from_either_form() {
        assert!(full_sync(&json!({"textDocumentSync": 1})));
        assert!(full_sync(&json!({"textDocumentSync": {"change": 1}})));
        assert!(!full_sync(&json!({"textDocumentSync": {"change": 2}})));
    }
}
