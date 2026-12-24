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
/// function/method and class/object shapes an agent cares about. Not
/// exhaustive (e.g. Kotlin properties aren't included): best-effort context,
/// not a resolution-accurate scope model.
const SCOPE_KINDS: &[SyntaxKind] = &[
    SyntaxKind::METHOD_DECL,
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::KT_FUN_DECL,
    SyntaxKind::KT_CLASS_DECL,
    SyntaxKind::KT_OBJECT_DECL,
];

/// Renders diagnostics as one structured JSON object per line (schema version
/// 1), each carrying `partial_ast`, `enclosing_scope`, `expected_tokens`, and
/// `recovery` alongside the fields [`crate::output::format_json`] emits.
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

/// The nearest enclosing function/method/class, by name and range — cheaper
/// for an agent to consume than raw line/col alone. `None` when `range` isn't
/// inside any of [`SCOPE_KINDS`] (e.g. a top-level import error).
fn enclosing_scope(root: &SyntaxNode, range: TextRange) -> Option<serde_json::Value> {
    let covering = root.covering_element(range);
    let start = match covering {
        NodeOrToken::Node(n) => n,
        NodeOrToken::Token(t) => t.parent()?,
    };
    let scope_node = std::iter::successors(Some(start), |n| n.parent())
        .find(|n| SCOPE_KINDS.contains(&n.kind()))?;
    let name = scope_name(&scope_node)?;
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
    let name_node = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME))?;
    name_node
        .children_with_tokens()
        .find_map(|c| c.into_token().filter(|t| t.kind() == SyntaxKind::IDENT))
        .map(|t| t.text().to_string())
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
mod tests {
    use std::sync::Arc;

    use vlie_common::{Diagnostic, DiagnosticKind};

    use super::*;

    fn diag(
        path: &str,
        source: &str,
        language: Language,
        range: (u32, u32),
        diagnostic: Diagnostic,
    ) -> FileDiagnostic {
        diag_with_severity(
            path,
            source,
            language,
            range,
            diagnostic.kind.default_severity(),
            diagnostic,
        )
    }

    fn diag_with_severity(
        path: &str,
        source: &str,
        language: Language,
        range: (u32, u32),
        severity: vlie_common::Severity,
        diagnostic: Diagnostic,
    ) -> FileDiagnostic {
        FileDiagnostic {
            path: PathBuf::from(path),
            source: Arc::from(source),
            language,
            severity,
            related: Vec::new(),
            fixes: Vec::new(),
            compilations: Vec::new(),
            partial: false,
            module: None,
            diagnostic: {
                let mut d = diagnostic;
                d.range = rowan::TextRange::new(range.0.into(), range.1.into());
                d
            },
        }
    }

    #[test]
    fn agent_format_attaches_expected_tokens_for_instrumented_diagnostic() {
        let source = "fun f() { val x = - }";
        let parsed = parse_kotlin(source, ParseMode::Full);
        let missing_operand = parsed
            .errors()
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .cloned()
            .expect("fixture should trigger KUnexpectedInExpression");

        let fd = diag(
            "src/F.kt",
            source,
            Language::Kotlin,
            (0, 0),
            missing_operand,
        );
        let out = format_agent(std::slice::from_ref(&fd));
        let value: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["code"], "K01022");
        let expected = value["expected_tokens"].as_array().unwrap();
        assert!(
            expected.len() > 1,
            "expected a non-trivial expected_tokens set, got {expected:?}"
        );
    }

    #[test]
    fn agent_format_reports_enclosing_scope_function_name() {
        let source = "class C {\n  fun broken() {\n    val x = -\n  }\n}\n";
        let parsed = parse_kotlin(source, ParseMode::Full);
        let missing_operand = parsed
            .errors()
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .cloned()
            .expect("fixture should trigger KUnexpectedInExpression");
        let range = (
            missing_operand.range.start().into(),
            missing_operand.range.end().into(),
        );

        let fd = diag("src/C.kt", source, Language::Kotlin, range, missing_operand);
        let out = format_agent(std::slice::from_ref(&fd));
        let value: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(value["enclosing_scope"]["name"], "broken");
        assert!(value["partial_ast"].is_object());
    }

    /// BUG-0103, issue #529: a `.vlie.toml` rule override changes a
    /// diagnostic's effective severity, which `json` already reports
    /// (`FileDiagnostic::severity`); `agent` must report the same value,
    /// not the code's unconfigured default.
    #[test]
    fn agent_format_reports_the_configured_severity_not_the_codes_default() {
        let source = "fun f() { val x = - }";
        let parsed = parse_kotlin(source, ParseMode::Full);
        let missing_operand = parsed
            .errors()
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .cloned()
            .expect("fixture should trigger KUnexpectedInExpression");
        assert_eq!(
            missing_operand.kind.default_severity(),
            vlie_common::Severity::Error,
            "fixture must start from a severity the override can be told apart from"
        );

        let fd = diag_with_severity(
            "src/F.kt",
            source,
            Language::Kotlin,
            (0, 0),
            vlie_common::Severity::Warning,
            missing_operand,
        );
        let out = format_agent(std::slice::from_ref(&fd));
        let value: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(value["severity"], "warning");
    }

    #[test]
    fn agent_format_degrades_gracefully_for_unparseable_language() {
        let fd = diag(
            "src/F.scala",
            "object F { val x = 1 }",
            Language::Scala,
            (0, 1),
            Diagnostic::new(
                DiagnosticKind::UnresolvedName,
                rowan::TextRange::new(0.into(), 1.into()),
            ),
        );
        let out = format_agent(std::slice::from_ref(&fd));
        let value: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(value["partial_ast"], serde_json::Value::Null);
        assert_eq!(value["enclosing_scope"], serde_json::Value::Null);
        assert_eq!(value["recovery"], serde_json::Value::Null);
    }

    fn sorted_keys(value: &serde_json::Value) -> Vec<String> {
        let mut keys: Vec<String> = value
            .as_object()
            .expect("expected JSON object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    }

    /// REQ-3218, REQ-3230: pins the exact schema field sets of `agent` output
    /// (schema version 1) so any accidental schema change fails CI.
    #[test]
    fn agent_schema_keys_are_pinned() {
        let source = "class C {\n  fun broken() {\n    val x = -\n  }\n}\n";
        let parsed = parse_kotlin(source, ParseMode::Full);
        let missing_operand = parsed
            .errors()
            .iter()
            .find(|d| d.kind == DiagnosticKind::KUnexpectedInExpression)
            .cloned()
            .expect("fixture should trigger KUnexpectedInExpression");
        let range = (
            missing_operand.range.start().into(),
            missing_operand.range.end().into(),
        );
        let fd = diag("src/C.kt", source, Language::Kotlin, range, missing_operand);
        let value: serde_json::Value =
            serde_json::from_str(format_agent(std::slice::from_ref(&fd)).trim()).unwrap();

        assert_eq!(value["schema_version"], SCHEMA_VERSION);
        assert_eq!(
            sorted_keys(&value),
            [
                "code",
                "enclosing_scope",
                "expected_tokens",
                "file",
                "message",
                "partial_ast",
                "range",
                "recovery",
                "schema_version",
                "severity",
            ]
        );
        assert_eq!(sorted_keys(&value["range"]), ["end", "start"]);
        assert_eq!(sorted_keys(&value["range"]["start"]), ["character", "line"]);
        assert_eq!(
            sorted_keys(&value["partial_ast"]),
            ["children", "kind", "range", "text"]
        );
        let first_leaf = value["partial_ast"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["text"].is_string())
            .expect("partial_ast should contain at least one leaf token");
        assert_eq!(
            sorted_keys(first_leaf),
            ["children", "kind", "range", "text"]
        );
        assert_eq!(
            sorted_keys(&value["enclosing_scope"]),
            ["kind", "name", "range"]
        );

        // Pin the non-null `recovery` object schema using syntax that produces
        // an `ERROR` node around the diagnostic range.
        let bad_java = "class C { @@@ }\n";
        let parsed_java = vlie_parser::parse_java(bad_java, ParseMode::Full);
        let err_diag = parsed_java
            .errors()
            .first()
            .cloned()
            .expect("malformed Java fixture should emit a syntax diagnostic");
        let err_range = (err_diag.range.start().into(), err_diag.range.end().into());
        let err_fd = diag(
            "src/Err.java",
            bad_java,
            Language::Java,
            err_range,
            err_diag,
        );
        let err_val: serde_json::Value =
            serde_json::from_str(format_agent(std::slice::from_ref(&err_fd)).trim()).unwrap();
        assert_eq!(sorted_keys(&err_val["recovery"]), ["range"]);

        let mut with_module = fd;
        with_module.module = Some(":app".to_string());
        let with_mod_val: serde_json::Value =
            serde_json::from_str(format_agent(std::slice::from_ref(&with_module)).trim()).unwrap();
        assert_eq!(
            sorted_keys(&with_mod_val),
            [
                "code",
                "enclosing_scope",
                "expected_tokens",
                "file",
                "message",
                "module",
                "partial_ast",
                "range",
                "recovery",
                "schema_version",
                "severity",
            ]
        );
    }

    /// REQ-3213: `agent` expresses `range` in 0-indexed UTF-16 code units
    /// while keeping CST spans (`partial_ast`, `enclosing_scope`) as UTF-8
    /// byte offsets.
    #[test]
    fn agent_format_uses_utf16_range_and_byte_cst_spans() {
        let source = "class A { void f() { String s = \"é😀\"; bad(); } }\n";
        let start = source.find("bad").unwrap() as u32;
        let end = start + 3;
        let fd = diag(
            "src/A.java",
            source,
            Language::Java,
            (start, end),
            Diagnostic::new(
                DiagnosticKind::UnresolvedName,
                rowan::TextRange::new(start.into(), end.into()),
            ),
        );
        let value: serde_json::Value =
            serde_json::from_str(format_agent(std::slice::from_ref(&fd)).trim()).unwrap();

        // Prefix before `bad`: `class A { void f() { String s = "é😀"; `
        // Length in UTF-16 units: 33 ASCII + 1 (`é`) + 2 (`😀`) + 3 (`"; `) = 39.
        assert_eq!(value["range"]["start"]["line"], 0);
        assert_eq!(value["range"]["start"]["character"], 39);
        assert_eq!(value["range"]["end"]["character"], 42);

        // CST span stays in UTF-8 byte offsets and covers `bad` at `start..end`.
        let scope_range = value["enclosing_scope"]["range"].as_array().unwrap();
        let scope_start = scope_range[0].as_u64().unwrap() as u32;
        let scope_end = scope_range[1].as_u64().unwrap() as u32;
        assert!(scope_start <= start && end <= scope_end);
    }

    /// REQ-3219: `partial_ast` stops recursing at `MAX_PARTIAL_AST_DEPTH` (8)
    /// levels and marks nodes at the cap with `"truncated": true` and
    /// `"children": []`.
    #[test]
    fn partial_ast_truncates_beyond_max_depth() {
        let open = "(".repeat(12);
        let close = ")".repeat(12);
        let source = format!("class Deep {{ int f() {{ return {open}1{close}; }} }}\n");
        let start = source.find("return").unwrap() as u32;
        let end = source.find(';').unwrap() as u32 + 1;
        let fd = diag(
            "src/Deep.java",
            &source,
            Language::Java,
            (start, end),
            Diagnostic::new(
                DiagnosticKind::UnresolvedName,
                rowan::TextRange::new(start.into(), end.into()),
            ),
        );
        let value: serde_json::Value =
            serde_json::from_str(format_agent(std::slice::from_ref(&fd)).trim()).unwrap();

        fn walk(
            node: &serde_json::Value,
            depth: usize,
            max_seen: &mut usize,
            truncated_at_cap: &mut usize,
        ) {
            *max_seen = (*max_seen).max(depth);
            let truncated = node.get("truncated").and_then(serde_json::Value::as_bool);
            let children = node["children"].as_array().expect("children array");
            if depth == MAX_PARTIAL_AST_DEPTH {
                if truncated == Some(true) {
                    *truncated_at_cap += 1;
                    assert_eq!(
                        sorted_keys(node),
                        ["children", "kind", "range", "text", "truncated"]
                    );
                    assert!(
                        children.is_empty(),
                        "truncated node must have empty children"
                    );
                    assert_eq!(node["text"], serde_json::Value::Null);
                }
            } else {
                assert!(
                    truncated.is_none(),
                    "node at depth {depth} (< {MAX_PARTIAL_AST_DEPTH}) must not be truncated"
                );
            }
            assert!(
                depth <= MAX_PARTIAL_AST_DEPTH,
                "partial_ast exceeded MAX_PARTIAL_AST_DEPTH ({MAX_PARTIAL_AST_DEPTH})"
            );
            for child in children {
                walk(child, depth + 1, max_seen, truncated_at_cap);
            }
        }

        let mut max_seen = 0;
        let mut truncated_at_cap = 0;
        walk(
            &value["partial_ast"],
            0,
            &mut max_seen,
            &mut truncated_at_cap,
        );
        assert_eq!(max_seen, MAX_PARTIAL_AST_DEPTH);
        assert!(
            truncated_at_cap > 0,
            "expected at least one truncated node at depth {MAX_PARTIAL_AST_DEPTH}"
        );
    }
}
