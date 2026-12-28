// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parse Bazel Build Event Protocol (BEP) NDJSON output to discover
//! `.vlie-target.json` files produced by the Vlie aspect and any failed targets.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use serde::Deserialize;

use crate::sync::options::SyncError;

/// Suffix of per-target JSON files written by the Vlie Bazel aspect.
pub(super) const TARGET_INFO_SUFFIX: &str = ".vlie-target.json";

/// Summary extracted from a Bazel BEP JSON file.
#[derive(Debug, Default)]
pub(super) struct BepSummary {
    /// Absolute paths of `.vlie-target.json` files produced by the build, in
    /// discovery order with duplicates removed.
    pub(super) target_files: Vec<PathBuf>,
    /// Target labels whose `targetCompleted` event reported `success: false`.
    pub(super) failed_targets: Vec<String>,
}

#[derive(Deserialize)]
struct BepEvent {
    #[serde(default)]
    id: Option<BepId>,
    #[serde(rename = "namedSetOfFiles", default)]
    named_set_of_files: Option<NamedSetOfFiles>,
    #[serde(default)]
    completed: Option<TargetCompleted>,
}

#[derive(Deserialize)]
struct BepId {
    #[serde(rename = "targetCompleted", default)]
    target_completed: Option<TargetCompletedId>,
}

#[derive(Deserialize)]
struct TargetCompletedId {
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
struct TargetCompleted {
    #[serde(default)]
    success: bool,
}

#[derive(Deserialize)]
struct NamedSetOfFiles {
    #[serde(default)]
    files: Vec<BepFile>,
}

#[derive(Deserialize)]
struct BepFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    uri: Option<String>,
    #[serde(rename = "pathPrefix", default)]
    path_prefix: Vec<String>,
}

/// Parse a Bazel `--build_event_json_file` (NDJSON) and collect all
/// `.vlie-target.json` paths and failed target labels.
pub(super) fn parse_bep(content: &str, execution_root: &Path) -> Result<BepSummary, SyncError> {
    let mut summary = BepSummary::default();
    let mut seen_files: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen_failed: FxHashSet<String> = FxHashSet::default();

    for (line_idx, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let event: BepEvent = serde_json::from_str(line).map_err(|err| {
            SyncError::ParseError(format!(
                "invalid Bazel build event JSON on line {}: {err}",
                line_idx + 1
            ))
        })?;

        if let Some(files) = event.named_set_of_files {
            for file in files.files {
                if !file.name.ends_with(TARGET_INFO_SUFFIX) {
                    continue;
                }
                if let Some(path) = resolve_bep_file(&file, execution_root)
                    && seen_files.insert(path.clone())
                {
                    summary.target_files.push(path);
                }
            }
        }

        if let Some(completed) = event.completed
            && !completed.success
            && let Some(label) = event
                .id
                .and_then(|id| id.target_completed)
                .and_then(|tc| tc.label)
            && seen_failed.insert(label.clone())
        {
            summary.failed_targets.push(label);
        }
    }

    Ok(summary)
}

fn resolve_bep_file(file: &BepFile, execution_root: &Path) -> Option<PathBuf> {
    if let Some(uri) = file.uri.as_deref()
        && let Some(path) = file_uri_to_path(uri)
    {
        return Some(path);
    }
    if file.name.is_empty() {
        return None;
    }
    let mut path = execution_root.to_path_buf();
    for segment in &file.path_prefix {
        path.push(segment);
    }
    path.push(&file.name);
    Some(path)
}

/// Convert a `file://` URI emitted by Bazel into a local [`PathBuf`].
pub(super) fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri
        .strip_prefix("file://localhost")
        .or_else(|| uri.strip_prefix("file://"))?;
    let decoded = percent_decode(rest)?;
    #[cfg(windows)]
    let decoded = {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[2] == b':' {
            decoded[1..].to_owned()
        } else {
            decoded
        }
    };
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_nibble(bytes[i + 1])?;
            let lo = hex_nibble(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
