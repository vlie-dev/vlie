// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic tokens of a file of about 1,000 lines, the size their budgets
//! name (REQ-1380, REQ-1381, REQ-8385).
//!
//! A cold request is the first one after an edit, sent once the document's
//! diagnostics have arrived, so the file is analyzed and no earlier request
//! has asked for the new text's tokens. A warm request repeats it on the
//! same text. Every request is timed to its last byte.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{REQUEST_TIMEOUT, file_uri, source_files};
use crate::lsp_client::Client;

/// The line count a measured file is chosen by, and how far from it a file
/// may be.
const LINES: usize = 1_000;
const TOLERANCE: usize = 100;

/// The lines a range request asks for.
const RANGE_LINES: usize = 100;

pub(super) const FULL_COLD: &str = "semanticTokens/full, cold";
const FULL_WARM: &str = "semanticTokens/full, warm";
const DELTA_COLD: &str = "semanticTokens/full/delta, cold";
pub(super) const DELTA_WARM: &str = "semanticTokens/full/delta, warm";
const RANGE_COLD: &str = "semanticTokens/range, cold";
const RANGE_WARM: &str = "semanticTokens/range, warm";

/// What a row's p95 is judged against, in seconds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) enum Budget {
    /// A latency the request must complete within.
    Latency(f64),
    /// A time the computation alone must stay under. The protocol latency
    /// holds the computation, so it can prove the budget met, never missed.
    Computation(f64),
}

/// Every row measured, with its budgets: REQ-1380's and REQ-8385's for a
/// cold full request, REQ-1381's for a cached delta.
pub(super) const ROWS: &[(&str, &[Budget])] = &[
    (
        FULL_COLD,
        &[Budget::Latency(0.030), Budget::Computation(0.020)],
    ),
    (FULL_WARM, &[]),
    (DELTA_COLD, &[]),
    (DELTA_WARM, &[Budget::Latency(0.005)]),
    (RANGE_COLD, &[]),
    (RANGE_WARM, &[]),
];

/// Each row's latencies in seconds.
pub(super) type Samples = Vec<(&'static str, f64)>;

/// The source file of `language` under `dir` nearest [`LINES`] lines, within
/// [`TOLERANCE`] of it, ties broken by path, so two runs measure the same
/// file.
pub(super) fn tokens_file(dir: &Path, language: &str) -> Option<PathBuf> {
    source_files(dir, language)
        .into_iter()
        .map(|(lines, path)| (lines.abs_diff(LINES), path))
        .filter(|(off, _)| *off <= TOLERANCE)
        .min()
        .map(|(_, path)| path)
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
        let (took, _) = document.full()?;
        samples.push((FULL_COLD, took));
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
    /// for the diagnostics of the new text, so the file is analyzed.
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
        self.request("textDocument/diagnostic", json!({}))?;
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
mod tests;
