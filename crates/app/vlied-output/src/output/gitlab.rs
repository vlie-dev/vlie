// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! GitLab Code Quality reports and their editor text provenance.

use std::path::PathBuf;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::Severity;
use vlie_lsp_protocol::text_source::TextSource;

use crate::FileDiagnostic;

use super::{diagnostic_fingerprint, locate_all, normalize_text_sources, path_to_json_string};

fn severity_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "major",
        Severity::Warning => "minor",
        Severity::Information | Severity::Hint => "info",
    }
}

fn disambiguated_fingerprint(base: &str, description: &str, ordinal: u32) -> String {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hasher.update(&(base.len() as u64).to_le_bytes());
    hasher.update(base.as_bytes());
    hasher.update(&(description.len() as u64).to_le_bytes());
    hasher.update(description.as_bytes());
    hasher.update(&ordinal.to_le_bytes());
    format!("{:016x}", hasher.digest())
}

/// Renders diagnostics as a deterministic GitLab Code Quality JSON array
/// (`REQ-8857`).
pub fn format(diagnostics: &[FileDiagnostic]) -> String {
    serde_json::to_string_pretty(&document(diagnostics, &[])).unwrap_or_default()
}

/// Build one complete report with editor text provenance.
pub(super) fn document(
    diagnostics: &[FileDiagnostic],
    text_sources: &[(PathBuf, TextSource)],
) -> serde_json::Value {
    let mut seen_base: FxHashMap<String, u32> = FxHashMap::default();
    let mut used: FxHashSet<String> = FxHashSet::default();
    let mut items: Vec<serde_json::Value> = locate_all(diagnostics)
        .iter()
        .map(|d| {
            let description = match &d.module {
                Some(module) => format!("{} [module {module}]", d.message),
                None => d.message.clone(),
            };
            let begin = if d.module.is_some() {
                1
            } else {
                d.start_line.saturating_add(1)
            };
            let base = diagnostic_fingerprint(d);
            let existing = seen_base.get(&base).copied();
            let fingerprint = if existing.is_none() && !used.contains(&base) {
                seen_base.insert(base.clone(), 1);
                base
            } else {
                let mut ordinal = existing.unwrap_or(1).max(1);
                let fp = loop {
                    let candidate = disambiguated_fingerprint(&base, &description, ordinal);
                    ordinal = ordinal.saturating_add(1);
                    if !seen_base.contains_key(&candidate) && used.insert(candidate.clone()) {
                        break candidate;
                    }
                };
                seen_base.insert(base, ordinal);
                fp
            };
            serde_json::json!({
                "description": description,
                "check_name": d.code,
                "fingerprint": fingerprint,
                "severity": severity_level(d.severity),
                "location": {
                    "path": path_to_json_string(&d.path),
                    "lines": {
                        "begin": begin,
                    },
                },
            })
        })
        .collect();

    if !text_sources.is_empty() {
        let sources = normalize_text_sources(text_sources);
        let by_path: FxHashMap<&str, TextSource> = sources
            .iter()
            .map(|(path, source)| (path.as_str(), *source))
            .collect();
        for item in &mut items {
            if let Some(source) = item["location"]["path"]
                .as_str()
                .and_then(|path| by_path.get(path).copied())
            {
                item["text_source"] = serde_json::json!(source.name());
            }
        }
        for (path, source) in &sources {
            items.push(provenance_item(path, *source));
        }
    }
    serde_json::Value::Array(items)
}

fn provenance_item(path_str: &str, source: TextSource) -> serde_json::Value {
    let source_name = source.name();
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hasher.update(&(path_str.len() as u64).to_le_bytes());
    hasher.update(path_str.as_bytes());
    hasher.update(b"text_source\0");
    hasher.update(source_name.as_bytes());
    let fingerprint = format!("{:016x}", hasher.digest());
    serde_json::json!({
        "description": format!("text_source={source_name}"),
        "check_name": "text_source",
        "fingerprint": fingerprint,
        "severity": "info",
        "location": {
            "path": path_str,
            "lines": {
                "begin": 1,
            },
        },
        "text_source": source_name,
    })
}
