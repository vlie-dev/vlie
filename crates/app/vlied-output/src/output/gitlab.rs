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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use vlie_diagnostics::{Diagnostic, DiagnosticKind};

    use super::*;

    fn sample_diag(path: &str, message_arg: &str) -> FileDiagnostic {
        FileDiagnostic {
            fixes: Vec::new(),
            path: PathBuf::from(path),
            source: Arc::from("class Foo {\n  bad\n}\n"),
            language: vlie_core::Language::Java,
            severity: Severity::Error,
            lint: DiagnosticKind::UnresolvedName.javac_lint(),
            related: Vec::new(),
            compilations: Vec::new(),
            partial: false,
            module: None,
            diagnostic: Diagnostic::with_args(
                DiagnosticKind::UnresolvedName,
                rowan::TextRange::new(14.into(), 17.into()),
                [message_arg.into()],
            ),
        }
    }

    #[test]
    fn three_or_more_identical_collisions_get_distinct_stable_fingerprints() {
        let d = sample_diag("src/Foo.java", "dup");
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&format(&[d.clone(), d.clone(), d.clone(), d])).unwrap();
        assert_eq!(items.len(), 4);
        let fps: Vec<&str> = items
            .iter()
            .map(|item| item["fingerprint"].as_str().unwrap())
            .collect();
        let unique: FxHashSet<&str> = fps.iter().copied().collect();
        assert_eq!(
            unique.len(),
            4,
            "all 4 fingerprints must be distinct: {fps:?}"
        );
        for fp in &fps {
            assert_eq!(fp.len(), 16);
            assert!(
                fp.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "expected lowercase hex: {fp}"
            );
        }
        assert_eq!(fps[0], "153e8d044d6ce681");
    }

    #[test]
    fn document_deduplicates_conflicting_text_sources_keeping_last() {
        let d = sample_diag("src/A.java", "x");
        let sources = [
            (PathBuf::from("src\\A.java"), TextSource::Disk),
            (PathBuf::from("src/A.java"), TextSource::Overlay),
        ];
        let doc = document(&[d], &sources);
        let items = doc.as_array().unwrap();
        assert_eq!(
            items.len(),
            2,
            "1 diagnostic + 1 deduplicated provenance item"
        );
        assert_eq!(items[0]["text_source"], "overlay");
        assert_eq!(items[1]["check_name"], "text_source");
        assert_eq!(items[1]["location"]["path"], "src/A.java");
        assert_eq!(items[1]["text_source"], "overlay");
    }
}
