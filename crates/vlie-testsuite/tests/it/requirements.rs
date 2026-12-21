// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The requirement-per-code test: every Java error code has a requirement in
//! force that states when it fires (REQ-9725, ADR-0393 step 1).
//!
//! A requirement states a code when its body names the code, as
//! `J05014 DuplicateRecordComponent`. A requirement that is withdrawn or
//! superseded is no longer in force, so it states nothing. The test fails,
//! naming each code, when no requirement in force names a Java code whose
//! descriptor makes it an error by default, other than Vlie's own failures
//! and the codes no stage emits.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::collections::BTreeSet;

use vlie_common::{Counterpart, DiagnosticKind, Severity};
use vlie_gold::layer::workspace_root;

/// The Java error codes the descriptor table defines and no stage emits, which
/// the Java catalog (SPC-1000) lists as such and which state no rule.
const NEVER_EMITTED: [&str; 2] = ["J00020", "J14007"];

/// Every code each requirement in force names in its body.
///
/// Requirements live in grouped topic files under `project/requirements/<topic>.md`
/// (`artifact: requirements`), where each requirement is a `## REQ-NNNN` section
/// carrying `- status: ...` lines, or as individual `REQ-*.md` files.
fn codes_stated() -> BTreeSet<String> {
    let dir = workspace_root().join("project/requirements");
    let mut stated = BTreeSet::new();
    let entries = std::fs::read_dir(&dir).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") || name == "README.md" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let (front, body) = split_front_matter(&text);
        if front.lines().any(|l| l.trim() == "artifact: requirements") {
            for section in split_requirement_sections(body) {
                let in_force = !section
                    .lines()
                    .any(|l| matches!(l.trim(), "- status: withdrawn" | "- status: superseded"));
                if in_force {
                    stated.extend(java_codes(section));
                }
            }
        } else if name.starts_with("REQ-") {
            let in_force = !front
                .lines()
                .any(|l| matches!(l.trim(), "status: withdrawn" | "status: superseded"));
            if in_force {
                stated.extend(java_codes(body));
            }
        }
    }
    stated
}

/// Splits a grouped requirements document body into individual `## REQ-...` sections.
fn split_requirement_sections(body: &str) -> Vec<&str> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.starts_with("## REQ-") {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let end = starts.get(i + 1).copied().unwrap_or(body.len());
            &body[start..end]
        })
        .collect()
}

/// The YAML front matter between the opening and closing `---`, and the
/// body after it.
fn split_front_matter(text: &str) -> (&str, &str) {
    let Some(rest) = text.strip_prefix("---\n") else {
        return ("", text);
    };
    match rest.find("\n---\n") {
        Some(end) => (&rest[..end], &rest[end + 5..]),
        None => ("", text),
    }
}

/// The Java codes, `J` and five digits, that `text` names as whole words.
fn java_codes(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for (i, _) in text.match_indices('J') {
        let code = &bytes[i..];
        if code.len() < 6 || !code[1..6].iter().all(u8::is_ascii_digit) {
            continue;
        }
        let before = i.checked_sub(1).map(|b| bytes[b]);
        let after = bytes.get(i + 6).copied();
        let word = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_');
        if !word(before) && !word(after) {
            out.push(text[i..i + 6].to_string());
        }
    }
    out
}

#[test]
fn every_java_error_code_has_a_requirement() {
    let stated = codes_stated();
    let missing: Vec<&str> = DiagnosticKind::ALL
        .iter()
        .filter(|kind| kind.code().starts_with('J'))
        .filter(|kind| kind.default_severity() == Severity::Error)
        // Vlie's own failures, such as an internal error, state no Java rule.
        .filter(|kind| kind.counterpart() != Counterpart::VlieOnly)
        .map(|kind| kind.code())
        .filter(|code| !NEVER_EMITTED.contains(code))
        .filter(|code| !stated.contains(*code))
        .collect();
    assert!(
        missing.is_empty(),
        "{} Java error codes have no requirement in force that names them:\n    {}",
        missing.len(),
        missing.join("\n    ")
    );
}

#[test]
fn a_code_is_read_as_a_whole_word() {
    assert_eq!(
        java_codes("J05014 fires, as `J01001`; J123456 and XJ05014 don't."),
        ["J05014", "J01001"]
    );
}
