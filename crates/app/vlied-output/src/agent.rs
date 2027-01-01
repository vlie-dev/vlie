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
//! `crates/vlie-parse-queries/src/parser/kotlin/expressions/03_prefix_parsing.rs`).

use std::path::Path;

use rowan::{NodeOrToken, TextRange};
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_java_at, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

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

#[cfg(feature = "test-utils")]
thread_local! {
    static AGENT_LINE_INDEX_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static RECOVERY_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Read and reset line-index and recovery-walk work done on this thread.
#[cfg(feature = "test-utils")]
pub fn take_agent_work() -> (usize, usize) {
    (
        AGENT_LINE_INDEX_BUILDS.with(|builds| builds.replace(0)),
        RECOVERY_VISITS.with(|visits| visits.replace(0)),
    )
}

/// Renders diagnostics as one structured JSON object per line (schema version
/// 1), each carrying `partial_ast`, `enclosing_scope`, `expected_tokens`,
/// `recovery`, and the `codeActions` of the `json` format (`REQ-9801`) alongside the fields [`crate::output::format_json`] emits.
///
/// Diagnostics for languages this module can't re-parse (anything but Java or
/// Kotlin/KotlinScript) still get a line — with `partial_ast`/
/// `enclosing_scope`/`recovery` all `null`, degrading gracefully rather than
/// dropping the diagnostic.
pub fn format_agent(diagnostics: &[FileDiagnostic]) -> String {
    // Every source allocation stays alive for the call through diagnostics.
    // The path and language also determine which parser entry point applies.
    let mut cst_cache: FxHashMap<(&Path, Language, usize, usize), Option<ParsedSource>> =
        FxHashMap::default();
    let mut line_indices = FxHashMap::default();
    let mut out = String::new();

    let mut located: Vec<(&FileDiagnostic, u32, u32, u32, u32, String)> = diagnostics
        .iter()
        .map(|d| {
            let index = crate::output::cached_line_index(&mut line_indices, &d.source);
            let range = d.diagnostic.range;
            let (start_line, start_char) =
                crate::output::line_col_utf16(index, &d.source, range.start().into());
            let (end_line, end_char) =
                crate::output::line_col_utf16(index, &d.source, range.end().into());
            let message = crate::output::labelled_message(d);
            (d, start_line, start_char, end_line, end_char, message)
        })
        .collect();
    #[cfg(feature = "test-utils")]
    AGENT_LINE_INDEX_BUILDS.with(|builds| builds.set(builds.get() + line_indices.len()));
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
            let key = (
                d.path.as_path(),
                d.language,
                d.source.as_ptr() as usize,
                d.source.len(),
            );
            cst_cache
                .entry(key)
                .or_insert_with(|| {
                    let file_name = d
                        .path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default();
                    parse_root(file_name, &d.source, d.language).map(|root| ParsedSource {
                        recovery: RecoveryIndex::new(&root),
                        root,
                    })
                })
                .as_ref()
        };

        let range = d.diagnostic.range;

        let expected_tokens: Vec<String> = d
            .diagnostic
            .context
            .as_ref()
            .map(|c| c.expected_tokens.iter().map(|k| format!("{k:?}")).collect())
            .unwrap_or_default();

        let (partial_ast, enclosing_scope, recovery) = match root {
            Some(parsed) if parsed.root.text_range().contains_range(range) => {
                let start = covering_node(&parsed.root, range);
                (
                    partial_ast(&start),
                    enclosing_scope(start).unwrap_or(serde_json::Value::Null),
                    parsed
                        .recovery
                        .span(range)
                        .unwrap_or(serde_json::Value::Null),
                )
            }
            _ => (
                serde_json::Value::Null,
                serde_json::Value::Null,
                serde_json::Value::Null,
            ),
        };

        let mut line = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "file": crate::output::path_to_json_string(&d.path),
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
            "codeActions": d.fixes,
        });
        if let Some(module) = &d.module {
            line["module"] = serde_json::json!(module);
        }
        out.push_str(&line.to_string());
        out.push('\n');
    }

    out
}

struct ParsedSource {
    root: SyntaxNode,
    recovery: RecoveryIndex,
}

/// The syntax tree of the file named `file_name`, read as the parse queries
/// read it: a `module-info.java` is a module descriptor.
pub fn parse_root(file_name: &str, source: &str, language: Language) -> Option<SyntaxNode> {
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

fn covering_node(root: &SyntaxNode, range: TextRange) -> SyntaxNode {
    match root.covering_element(range) {
        NodeOrToken::Node(node) => node,
        NodeOrToken::Token(token) => token.parent().unwrap_or_else(|| root.clone()),
    }
}

/// The parent of the covering node, for a little surrounding context.
fn partial_ast(start: &SyntaxNode) -> serde_json::Value {
    let subtree_root = start.parent().unwrap_or_else(|| start.clone());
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
fn enclosing_scope(start: SyntaxNode) -> Option<serde_json::Value> {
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

/// ERROR ranges in preorder, retaining only those that advance the
/// furthest end. Finds the first containing recovery range efficiently.
pub struct RecoveryIndex(Vec<TextRange>);

impl RecoveryIndex {
    /// Index the recovery nodes of a parsed syntax tree in preorder.
    pub fn new(root: &SyntaxNode) -> Self {
        Self(recovery_ranges(root))
    }

    /// The first ERROR range containing the diagnostic start, including a
    /// range ending exactly there, in the agent report's JSON shape.
    pub fn span(&self, range: TextRange) -> Option<serde_json::Value> {
        recovery_span(&self.0, range)
    }
}

/// ERROR ranges in preorder have nondecreasing starts. A range ending at
/// or before the furthest preceding end cannot be the first containing
/// match, so retain only the ranges with a new furthest end.
fn recovery_ranges(root: &SyntaxNode) -> Vec<TextRange> {
    let mut ranges: Vec<TextRange> = Vec::new();
    for node in root.descendants() {
        #[cfg(feature = "test-utils")]
        RECOVERY_VISITS.with(|visits| visits.set(visits.get() + 1));
        if node.kind() == SyntaxKind::ERROR {
            let range = node.text_range();
            if ranges
                .last()
                .is_none_or(|previous| previous.end() < range.end())
            {
                ranges.push(range);
            }
        }
    }
    ranges
}

/// The first ERROR range containing the diagnostic start, including a range
/// ending exactly there. This is the same preorder choice as the CST walk.
fn recovery_span(ranges: &[TextRange], range: TextRange) -> Option<serde_json::Value> {
    let offset = range.start();
    let index = ranges.partition_point(|recovery| recovery.end() < offset);
    let recovery = ranges
        .get(index)
        .filter(|recovery| recovery.start() <= offset)?;
    Some(serde_json::json!({
        "range": [u32::from(recovery.start()), u32::from(recovery.end())]
    }))
}
