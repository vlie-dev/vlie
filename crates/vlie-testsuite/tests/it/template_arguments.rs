// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The literal-argument test: no emitter selects among distinct conditions
//! with a text argument of its own (REQ-9205).
//!
//! A message template that names a condition does so in its static text, so
//! every condition has its own code. An emitter that passes a string literal
//! into a diagnostic's arguments could pick the condition with that text
//! instead (`"hide"` or `"override"` in one template). The test finds each
//! literal an emitter passes to `Diagnostic::with_args` and fails on one that
//! isn't in the reviewed list below, where each entry is a name, a type, a
//! modifier or a connective that a template displays, or the detail of a
//! failure that a dynamic template forwards.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

use std::collections::BTreeSet;
use std::path::Path;

use vlie_gold::layer::workspace_root;

/// Each `(file name, literal)` an emitter passes as a diagnostic argument,
/// reviewed as a displayed name, type, modifier or connective, or as failure
/// detail.
const REVIEWED: &[(&str, &str)] = &[
    ("annotations.rs", ", "),
    ("annotations.rs", "Annotation"),
    ("call.rs", "0 arguments"),
    ("call.rs", "the bounds of this invocation didn't settle"),
    ("call.rs", "type inference"),
    ("call.rs", "{owner_label}.{method_name}"),
    ("call.rs", "{} {was_were}"),
    ("checked.rs", ", "),
    ("checked.rs", "Throwable"),
    ("class_file_access.rs", "package-private"),
    ("class_object.rs", "'{member_name}'"),
    ("class_object.rs", "0"),
    ("context.rs", "this"),
    ("context.rs", "{owner}.{name}"),
    ("deprecation.rs", "package declaration"),
    ("anonymous_deprecation.rs", "{class}()"),
    ("deprecation.rs", "{name}()"),
    ("deprecation.rs", "{}()"),
    ("diagnostics.rs", "Map<K, V>"),
    ("diagnostics.rs", "int"),
    ("expr.rs", "String"),
    ("flow.rs", " and "),
    ("flow.rs", "boolean"),
    ("flow.rs", "int"),
    ("flow_diagnostics.rs", "an inner class"),
    ("func.rs", "void"),
    ("import_map.rs", "private"),
    ("inheritance.rs", "<library>"),
    ("lint.rs", "{shown}[]"),
    ("member_access.rs", "the unnamed module"),
    ("modules.rs", "static"),
    ("overload.rs", "'::{referenced}'"),
    ("overload.rs", "a lambda neither void- nor value-compatible"),
    ("overload.rs", "a lambda taking {arity} parameter(s)"),
    ("overload.rs", "{elem_name}[]"),
    ("resolution.rs", "var"),
    ("resolve.rs", "private"),
    ("resolve.rs", "{owner_label}.{field_name}"),
    ("serial.rs", "' or '"),
];

/// Every `.rs` file under `dir` that is library code, not a test.
fn library_sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "tests") {
                continue;
            }
            library_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs")
            && path.file_name().is_some_and(|n| n != "tests.rs")
        {
            out.push(path);
        }
    }
}

/// The string literals in the arguments after the kind of each
/// `with_args(` call in `text`.
fn argument_literals(text: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for (at, call) in text.match_indices("with_args(") {
        let body = &text[at + call.len()..];
        let mut depth = 1usize;
        let mut end = body.len();
        for (i, c) in body.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some((_, arguments)) = body[..end].split_once(',') else {
            continue;
        };
        let mut rest = arguments;
        while let Some(open) = rest.find('"') {
            let tail = &rest[open + 1..];
            let mut close = None;
            let mut escaped = false;
            for (i, c) in tail.char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    close = Some(i);
                    break;
                }
            }
            let Some(close) = close else { break };
            literals.push(tail[..close].to_string());
            rest = &tail[close + 1..];
        }
    }
    literals
}

#[test]
fn no_emitter_selects_its_condition_with_a_literal_argument() {
    let reviewed: BTreeSet<(&str, &str)> = REVIEWED.iter().copied().collect();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(workspace_root().join("crates")).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            library_sources(&src, &mut files);
        }
    }
    let mut unreviewed = BTreeSet::new();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).unwrap();
        for literal in argument_literals(&text) {
            if !reviewed.contains(&(name.as_str(), literal.as_str())) {
                unreviewed.insert(format!("{name}: {literal:?}"));
            }
        }
    }
    assert!(
        unreviewed.is_empty(),
        "these emitters pass a literal argument no review has cleared; give each condition its own code, or add a displayed name or type to REVIEWED:\n{}",
        unreviewed.into_iter().collect::<Vec<_>>().join("\n")
    );
}
