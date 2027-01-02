// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parse Bazel Build Event Protocol (BEP) NDJSON output to discover
//! `.vlie-target.json` files produced by the Vlie aspect and any failed targets.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use serde::Deserialize;

use vlie_sync_core::options::SyncError;

/// Suffix of per-target JSON files written by the Vlie Bazel aspect.
const TARGET_INFO_SUFFIX: &str = ".vlie-target.json";

/// Summary extracted from a Bazel BEP JSON file.
#[derive(Debug, Default)]
pub struct BepSummary {
    /// Absolute paths of `.vlie-target.json` files produced by the build, in
    /// discovery order with duplicates removed.
    pub target_files: Vec<PathBuf>,
    /// Target labels whose `targetCompleted` event reported `success: false`.
    pub failed_targets: Vec<String>,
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

/// Stream-parse a Bazel `--build_event_json_file` (NDJSON) line by line so
/// large monorepo BEP files are never buffered whole in memory.
pub fn parse_bep_reader(
    mut reader: impl std::io::BufRead,
    execution_root: &Path,
) -> Result<BepSummary, SyncError> {
    let mut summary = BepSummary::default();
    let mut seen_files: FxHashSet<PathBuf> = FxHashSet::default();
    let mut seen_failed: FxHashSet<String> = FxHashSet::default();
    let mut raw_line = String::new();
    let mut line_idx = 0usize;

    loop {
        raw_line.clear();
        let n = reader.read_line(&mut raw_line)?;
        if n == 0 {
            break;
        }
        let line = raw_line.trim();
        if line.is_empty() {
            line_idx += 1;
            continue;
        }
        let event: BepEvent = serde_json::from_str(line).map_err(|err| {
            SyncError::ParseError(format!(
                "invalid Bazel build event JSON on line {}: {err}",
                line_idx + 1
            ))
        })?;
        line_idx += 1;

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
fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let after_scheme = uri.strip_prefix("file://")?;
    let rest = if after_scheme.starts_with("localhost/") {
        // Keep the leading `/` so Unix paths remain absolute and Windows
        // `/C:/...` paths trim cleanly below.
        &after_scheme["localhost".len()..]
    } else if after_scheme.starts_with('/') {
        after_scheme
    } else {
        return None;
    };
    let decoded = percent_decode(rest)?;
    if decoded.contains('\0') {
        return None;
    }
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
        if bytes[i] == b'%' {
            let hi = hex_nibble(*bytes.get(i + 1)?)?;
            let lo = hex_nibble(*bytes.get(i + 2)?)?;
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
