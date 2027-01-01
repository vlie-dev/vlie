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
//! which the server logs under the answer's result id
//! ([`crate::lsp::tokens::LOG_FILTER`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::{REQUEST_TIMEOUT, file_uri, readiness};
use vlie_bench_harness::budgets::Budget as Threshold;
use vlie_bench_harness::lsp_client::Client;
use vlie_bench_harness::record::Bound;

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
pub const LOG_FILTER: &str = "warn,vlie_lsp::semantic=debug";

/// Latency of the first full request after an edit.
pub const FULL_COLD: &str = "semanticTokens/full, cold";
/// Time the server spent computing a full request.
pub const COMPUTE_COLD: &str = "semanticTokens/full, computation";
/// Latency of a full request on unchanged text.
pub const FULL_WARM: &str = "semanticTokens/full, warm";
const DELTA_COLD: &str = "semanticTokens/full/delta, cold";
/// Latency of a cached delta request.
pub const DELTA_WARM: &str = "semanticTokens/full/delta, warm";
const RANGE_COLD: &str = "semanticTokens/range, cold";
const RANGE_WARM: &str = "semanticTokens/range, warm";

/// Every row measured, with its budget at p95, if it has one: REQ-1380's for
/// a cold full request, REQ-8385's for its computation, REQ-1381's for a
/// cached delta.
pub const ROWS: &[(&str, Option<Bound>)] = &[
    (FULL_COLD, Some(Threshold::ColdFullTokens.bound())),
    (COMPUTE_COLD, Some(Threshold::SemanticTokens.bound())),
    (FULL_WARM, None),
    (DELTA_COLD, None),
    (DELTA_WARM, Some(Threshold::CachedDeltaTokens.bound())),
    (RANGE_COLD, None),
    (RANGE_WARM, None),
];

/// Each row's latencies in seconds.
pub type Samples = Vec<(&'static str, f64)>;

/// The one of `sources` nearest `LINES` lines, within `TOLERANCE` of it,
/// ties broken by path, so two runs measure the same file.
pub fn nearest(sources: &[(usize, PathBuf)]) -> Option<&Path> {
    sources
        .iter()
        .map(|(lines, path)| (lines.abs_diff(LINES), path))
        .filter(|(off, _)| *off <= TOLERANCE)
        .min()
        .map(|(_, path)| path.as_path())
}

/// Time `rounds` rounds of full, delta and range requests on `file`, which
/// is opened unless it is `open` already.
pub fn sample(client: &mut Client, file: &Path, open: &str, rounds: usize) -> Result<Samples> {
    sample_mode(client, file, open, rounds, false)
}

pub(super) fn sample_mode(
    client: &mut Client,
    file: &Path,
    open: &str,
    rounds: usize,
    checks_only: bool,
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
        checks_only,
    };
    let lines = text.lines().count();
    let mut samples = Samples::new();
    for round in 0..rounds {
        document.edit()?;
        let (took, id) = document.full()?;
        samples.push((FULL_COLD, took));
        samples.push((
            COMPUTE_COLD,
            if checks_only {
                0.0
            } else {
                computation(document.client, &document.uri, &id)?
            },
        ));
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
    checks_only: bool,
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
        let took = if self.checks_only {
            Duration::ZERO
        } else {
            response.to_last_byte()
        };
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

/// The seconds the server logged for computing the answer `id`. The line
/// travels apart from the answer, so it may arrive after it.
pub fn computation(client: &mut Client, uri: &str, id: &str) -> Result<f64> {
    let line = format!("semantic tokens {id} computed in ");
    let took = |message: &Value| {
        let message = message["params"]["message"].as_str()?;
        let (_, took) = message.split_once(&line)?;
        took.strip_suffix(" us")?.parse::<u64>().ok()
    };
    let logged = client
        .wait_notification(LOG_TIMEOUT, |m| took(m).is_some())
        .with_context(|| format!("no computation time for the tokens of {}", uri))?;
    match took(&logged.value) {
        Some(micros) => Ok(micros as f64 / 1e6),
        None => bail!("no computation time for the tokens of {}", uri),
    }
}
