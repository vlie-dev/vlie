// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check`'s structured diagnostic format for coding agents (`REQ-3230`).
//!
//! Unlike [`crate::output`]'s formats, this one attaches structured context an
//! LLM agent can use without re-deriving it: the partial AST around the error,
//! the enclosing function/class, the token kinds that would have been valid,
//! and the parser's recovery span. All of it is derived by re-parsing each
//! file's source (already carried on [`FileDiagnostic`]) — no Salsa access is
//! needed, so this stays a pure `&[FileDiagnostic] -> String` function like
//! [`crate::output`]'s formatters.
//!
//! **Schema version 1 (`REQ-3218`).** Every emitted line carries
//! `"schema_version": 1`, so consumers can detect a breaking change without an
//! out-of-band contract.
//!
//! The `expected_tokens` field comes from parser call sites instrumented with
//! `Parser::error_diagnostic_expecting` (see
//! `crates/vlie-parser/src/parser/kotlin/expressions/03_prefix_parsing.rs`).

use std::path::{Path, PathBuf};

use rowan::{NodeOrToken, TextRange};
use rustc_hash::FxHashMap;
use vlie_common::{Language, SyntaxKind};
use vlie_parser::{AstNode, LineIndex, ParseMode, SyntaxNode, parse_java_at, parse_kotlin};

use crate::FileDiagnostic;

/// Schema version emitted on every line of `agent` output (`REQ-3218`).
const SCHEMA_VERSION: u32 = 1;

/// Defensive recursion cap on partial-AST serialization (`REQ-3219`) — a
/// pathologically deep expression degrades to a truncated subtree with
/// `"truncated": true` and `"children": []` instead of blowing the stack or
/// flooding the output.
const MAX_PARTIAL_AST_DEPTH: usize = 8;

/// Node kinds treated as an "enclosing scope" for [`enclosing_scope`] — the
/// declarations an agent cares about when locating a diagnostic. Best-effort
/// context, not a resolution-accurate scope model.
const SCOPE_KINDS: &[SyntaxKind] = &[
    SyntaxKind::METHOD_DECL,
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::CONSTRUCTOR_DECL,
    SyntaxKind::ANNOTATION_DECL,
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
    SyntaxKind::KT_PROPERTY_DECL,
    SyntaxKind::KT_PRIMARY_CONSTRUCTOR,
    SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
];

/// Renders diagnostics as one structured JSON object per line (schema version
/// 1), each carrying `partial_ast`, `enclosing_scope`, `expected_tokens`,
/// `recovery`, and the `fixes` of the `json` format (`REQ-9801`) alongside the fields [`crate::output::format_json`] emits.
///
/// Diagnostics for languages this module can't re-parse (anything but Java or
/// Kotlin/KotlinScript) still get a line — with `partial_ast`/
/// `enclosing_scope`/`recovery` all `null`, degrading gracefully rather than
/// dropping the diagnostic.
pub fn format_agent(diagnostics: &[FileDiagnostic]) -> String {
    let mut cst_cache: FxHashMap<(PathBuf, u64), Option<SyntaxNode>> = FxHashMap::default();
    let mut out = String::new();

    let mut located: Vec<(&FileDiagnostic, u32, u32, u32, u32, String)> = diagnostics
        .iter()
        .map(|d| {
            let index = LineIndex::new(&d.source);
            let range = d.diagnostic.range;
            let (start_line, start_char) =
                crate::output::line_col_utf16(&index, &d.source, range.start().into());
            let (end_line, end_char) =
                crate::output::line_col_utf16(&index, &d.source, range.end().into());
            let message = crate::output::labelled_message(d);
            (d, start_line, start_char, end_line, end_char, message)
        })
        .collect();
    located.sort_by(|a, b| {
        (
            &a.0.path,
            a.1,
            a.2,
            a.0.diagnostic.code(),
            a.3,
            a.4,
            &a.5,
            &a.0.module,
        )
            .cmp(&(
                &b.0.path,
                b.1,
                b.2,
                b.0.diagnostic.code(),
                b.3,
                b.4,
                &b.5,
                &b.0.module,
            ))
    });

    for (d, start_line, start_char, end_line, end_char, message) in located {
        let root = if d.partial {
            None
        } else {
            let key = (d.path.clone(), source_fingerprint(&d.source));
            cst_cache
                .entry(key)
                .or_insert_with(|| {
                    let file_name = d
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default();
                    parse_root(file_name, &d.source, d.language)
                })
                .clone()
        };

        let range = d.diagnostic.range;

        let expected_tokens: Vec<String> = d
            .diagnostic
            .context
            .as_ref()
            .map(|c| c.expected_tokens.iter().map(|k| format!("{k:?}")).collect())
            .unwrap_or_default();

        let (partial_ast, enclosing_scope, recovery) = match &root {
            Some(root) => (
                partial_ast(root, range),
                enclosing_scope(root, range).unwrap_or(serde_json::Value::Null),
                recovery_span(root, range).unwrap_or(serde_json::Value::Null),
            ),
            None => (
                serde_json::Value::Null,
                serde_json::Value::Null,
                serde_json::Value::Null,
            ),
        };

        let mut line = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "file": path_to_json_string(&d.path),
            "range": {
                "start": { "line": start_line, "character": start_char },
                "end": { "line": end_line, "character": end_char },
            },
            "severity": crate::output::severity_plain_label(d.severity),
            "code": d.diagnostic.code(),
            "message": message,
            "partial_ast": partial_ast,
            "enclosing_scope": enclosing_scope,
            "expected_tokens": expected_tokens,
            "recovery": recovery,
            "fixes": d.fixes,
        });
        if let Some(module) = &d.module {
            line["module"] = serde_json::json!(module);
        }
        out.push_str(&line.to_string());
        out.push('\n');
    }

    out
}

/// Cheap per-file cache key so files with many diagnostics only get re-parsed
/// once. Not a cryptographic hash — collisions would only cost a redundant
/// re-parse, never correctness, since the cache is scoped to one
/// `format_agent` call.
fn source_fingerprint(source: &str) -> u64 {
    xxhash_rust::xxh3::xxh3_64(source.as_bytes())
}

/// The syntax tree of the file named `file_name`, read as the parse queries
/// read it: a `module-info.java` is a module descriptor.
fn parse_root(file_name: &str, source: &str, language: Language) -> Option<SyntaxNode> {
    match language {
        Language::Java => Some(
            parse_java_at(file_name, source, ParseMode::Full)
                .tree()
                .syntax()
                .clone(),
        ),
        Language::Kotlin | Language::KotlinScript => Some(
            parse_kotlin(source, ParseMode::Full)
                .tree()
                .syntax()
                .clone(),
        ),
        Language::Unknown | Language::Groovy | Language::Scala | Language::Clojure => None,
    }
}

fn path_to_json_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The CST subtree around `range`: the smallest covering element's parent (for
/// a little surrounding context), serialized as `kind`/`range`/`children`/`text`
/// nodes (see `project/specs/SPC-0760-cli-output-formats.md`).
fn partial_ast(root: &SyntaxNode, range: TextRange) -> serde_json::Value {
    let covering = root.covering_element(range);
    let start = match &covering {
        NodeOrToken::Node(n) => n.clone(),
        NodeOrToken::Token(t) => t.parent().unwrap_or_else(|| root.clone()),
    };
    let subtree_root = start.parent().unwrap_or(start);
    serialize_node(&subtree_root, MAX_PARTIAL_AST_DEPTH)
}

fn serialize_node(node: &SyntaxNode, depth: usize) -> serde_json::Value {
    let range = [
        u32::from(node.text_range().start()),
        u32::from(node.text_range().end()),
    ];
    if depth == 0 {
        return serde_json::json!({
            "kind": format!("{:?}", node.kind()),
            "range": range,
            "children": [],
            "text": null,
            "truncated": true,
        });
    }
    let children: Vec<serde_json::Value> = node
        .children_with_tokens()
        .map(|child| match child {
            NodeOrToken::Node(n) => serialize_node(&n, depth - 1),
            NodeOrToken::Token(t) => serde_json::json!({
                "kind": format!("{:?}", t.kind()),
                "range": [u32::from(t.text_range().start()), u32::from(t.text_range().end())],
                "children": [],
                "text": t.text(),
            }),
        })
        .collect();
    serde_json::json!({
        "kind": format!("{:?}", node.kind()),
        "range": range,
        "children": children,
        "text": null,
    })
}

/// The nearest enclosing named declaration from [`SCOPE_KINDS`], by name and
/// range — cheaper for an agent to consume than raw line/col alone. Nameless
/// scope nodes (such as a destructuring `KT_PROPERTY_DECL`) are skipped so the
/// walk continues to the next enclosing scope. `None` when `range` isn't inside
/// any named scope (e.g. a top-level import error).
fn enclosing_scope(root: &SyntaxNode, range: TextRange) -> Option<serde_json::Value> {
    let covering = root.covering_element(range);
    let start = match covering {
        NodeOrToken::Node(n) => n,
        NodeOrToken::Token(t) => t.parent()?,
    };
    let (scope_node, name) = std::iter::successors(Some(start), |n| n.parent())
        .filter(|n| SCOPE_KINDS.contains(&n.kind()))
        .find_map(|n| scope_name(&n).map(|name| (n, name)))?;
    Some(serde_json::json!({
        "name": name,
        "kind": format!("{:?}", scope_node.kind()),
        "range": [
            u32::from(scope_node.text_range().start()),
            u32::from(scope_node.text_range().end()),
        ],
    }))
}

fn scope_name(node: &SyntaxNode) -> Option<String> {
    if matches!(
        node.kind(),
        SyntaxKind::KT_PRIMARY_CONSTRUCTOR | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
    ) {
        return Some("constructor".to_string());
    }
    if let Some(name_node) = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME))
        && let Some(ident) = name_node
            .children_with_tokens()
            .find_map(|c| c.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
    {
        return Some(ident.text().to_string());
    }
    if is_companion_object(node) {
        return Some("Companion".to_string());
    }
    None
}

fn is_companion_object(node: &SyntaxNode) -> bool {
    if node.kind() != SyntaxKind::KT_OBJECT_DECL {
        return false;
    }
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .is_some_and(|t| t.kind() == SyntaxKind::IDENT && t.text() == "companion")
            })
        })
}

/// The parser's resync span for this diagnostic, if it produced one: the
/// nearest `ERROR`-kind node overlapping or immediately adjacent to `range`.
/// `None` when the diagnostic didn't come with a recovery-consumed region
/// (most don't — only `error_and_bump_diagnostic`/`recover` wrap tokens in an
/// `ERROR` node).
fn recovery_span(root: &SyntaxNode, range: TextRange) -> Option<serde_json::Value> {
    let node = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ERROR)
        .find(|n| {
            let r = n.text_range();
            r.contains_range(range) || r.end() == range.start() || r.contains(range.start())
        })?;
    Some(serde_json::json!({
        "range": [u32::from(node.text_range().start()), u32::from(node.text_range().end())],
    }))
}

#[cfg(test)]
mod tests;
