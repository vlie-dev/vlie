// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! SARIF 2.1.0 diagnostic output formatting and shared diagnostic fingerprints.

use std::path::PathBuf;

use rustc_hash::FxHashSet;
use vlie_diagnostics::Severity;

use crate::FileDiagnostic;

use super::{Located, locate_all, normalize_text_sources, path_to_json_string, source_record};

/// SARIF `level`, per `SPC-0760`'s mapping (`error→error`,
/// `warning→warning`, `info→note`). SARIF has no fourth level distinct from `note`, so `Hint`
/// collapses into it too — SARIF consumers (GitHub Code Scanning, etc.) have
/// no lower tier to place it in.
fn severity_sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information | Severity::Hint => "note",
    }
}

/// A version- and OS-stable fingerprint for one diagnostic, shared by SARIF
/// `partialFingerprints["vlie/v1"]` and GitLab Code Quality `fingerprint` so
/// consumers can match a finding across runs and toolchains (`REQ-3216`): the
/// 64-bit xxHash3 digest over length-framed `/` normalized path bytes,
/// little-endian 0-indexed line/UTF-16-column bounds, and length-framed
/// diagnostic code bytes, formatted as 16 lowercase hex digits.
pub(super) fn diagnostic_fingerprint(d: &Located<'_>) -> String {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    let path = path_to_json_string(&d.path);
    hasher.update(&(path.len() as u64).to_le_bytes());
    hasher.update(path.as_bytes());
    hasher.update(&d.start_line.to_le_bytes());
    hasher.update(&d.start_col.to_le_bytes());
    hasher.update(&d.end_line.to_le_bytes());
    hasher.update(&d.end_col.to_le_bytes());
    hasher.update(&(d.code.len() as u64).to_le_bytes());
    hasher.update(d.code.as_bytes());
    format!("{:016x}", hasher.digest())
}

/// Renders diagnostics as a single SARIF 2.1.0 log, deduplicating rules by
/// code into `runs[0].tool.driver.rules` (`REQ-3228`).
pub fn format_sarif(diagnostics: &[FileDiagnostic], tool_version: &str) -> String {
    serde_json::to_string_pretty(&sarif_document(diagnostics, tool_version, &[]))
        .unwrap_or_default()
}

pub fn sarif_document(
    diagnostics: &[FileDiagnostic],
    tool_version: &str,
    text_sources: &[(PathBuf, vlie_lsp_protocol::text_source::TextSource)],
) -> serde_json::Value {
    let located = locate_all(diagnostics);

    let mut seen_rules: FxHashSet<&'static str> = FxHashSet::default();
    let mut rules: Vec<(&'static str, &'static str, Severity)> = Vec::new();
    for d in &located {
        if seen_rules.insert(d.code) {
            rules.push((d.code, d.name, d.default_severity));
        }
    }
    rules.sort_by_key(|(code, _, _)| *code);

    let rules_json: Vec<serde_json::Value> = rules
        .iter()
        .map(|(code, name, severity)| {
            serde_json::json!({
                "id": code,
                "name": name,
                "shortDescription": { "text": name },
                "defaultConfiguration": { "level": severity_sarif_level(*severity) },
                "helpUri": format!("https://vlie.dev/diagnostics/{code}"),
            })
        })
        .collect();

    let results_json: Vec<serde_json::Value> = located
        .iter()
        .map(|d| {
            let mut properties = serde_json::json!({ "tags": d.tags });
            if let Some(module) = &d.module {
                properties["module"] = serde_json::json!(module);
            }
            serde_json::json!({
                "ruleId": d.code,
                "partialFingerprints": { "vlie/v1": diagnostic_fingerprint(d) },
                "level": severity_sarif_level(d.severity),
                "message": { "text": d.message },
                "properties": properties,
                "relatedLocations": d.related.iter().enumerate().map(|(id, r)| serde_json::json!({
                    "id": id,
                    "message": { "text": r.message },
                    "physicalLocation": {
                        "artifactLocation": { "uri": path_to_json_string(&r.path) },
                        "region": {
                            "startLine": r.start_line.saturating_add(1),
                            "startColumn": r.start_col.saturating_add(1),
                            "endLine": r.end_line.saturating_add(1),
                            "endColumn": r.end_col.saturating_add(1),
                        }
                    }
                })).collect::<Vec<_>>(),
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": path_to_json_string(&d.path) },
                        "region": {
                            "startLine": d.start_line.saturating_add(1),
                            "startColumn": d.start_col.saturating_add(1),
                            "endLine": d.end_line.saturating_add(1),
                            "endColumn": d.end_col.saturating_add(1),
                        }
                    }
                }]
            })
        })
        .collect();

    let mut doc = serde_json::json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "vlie",
                    "version": tool_version,
                    "rules": rules_json,
                }
            },
            "results": results_json,
        }]
    });

    if !text_sources.is_empty() {
        let sources = normalize_text_sources(text_sources);
        let records: Vec<_> = sources
            .iter()
            .map(|(path, source)| source_record(path, *source))
            .collect();
        doc["runs"][0]["properties"]["textSources"] = serde_json::json!(records);
    }
    doc
}
