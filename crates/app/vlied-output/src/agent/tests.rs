// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use vlie_diagnostics::{Diagnostic, DiagnosticKind};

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
    severity: vlie_diagnostics::Severity,
    diagnostic: Diagnostic,
) -> FileDiagnostic {
    FileDiagnostic {
        path: PathBuf::from(path),
        source: Arc::from(source),
        language,
        severity,
        lint: diagnostic.kind.javac_lint(),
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
        vlie_diagnostics::Severity::Error,
        "fixture must start from a severity the override can be told apart from"
    );

    let fd = diag_with_severity(
        "src/F.kt",
        source,
        Language::Kotlin,
        (0, 0),
        vlie_diagnostics::Severity::Warning,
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
            "fixes",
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
    let parsed_java = vlie_parse_queries::parse_java(bad_java, ParseMode::Full);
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
            "fixes",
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

fn enclosing_scope_at(
    path: &str,
    source: &str,
    language: Language,
    needle: &str,
) -> serde_json::Value {
    let start = source.find(needle).expect("needle in fixture") as u32;
    let end = start + needle.len() as u32;
    let fd = diag(
        path,
        source,
        language,
        (start, end),
        Diagnostic::new(
            DiagnosticKind::UnresolvedName,
            rowan::TextRange::new(start.into(), end.into()),
        ),
    );
    let value: serde_json::Value =
        serde_json::from_str(format_agent(std::slice::from_ref(&fd)).trim()).unwrap();
    value["enclosing_scope"].clone()
}

fn assert_enclosing_scope(
    path: &str,
    source: &str,
    language: Language,
    needle: &str,
    expected_kind: &str,
    expected_name: &str,
    expected_decl: &str,
) {
    let scope = enclosing_scope_at(path, source, language, needle);
    assert_eq!(scope["kind"], expected_kind);
    assert_eq!(scope["name"], expected_name);
    let range = scope["range"].as_array().expect("scope range array");
    let start = range[0].as_u64().expect("range start") as usize;
    let end = range[1].as_u64().expect("range end") as usize;
    assert_eq!(
        source[start..end].trim(),
        expected_decl,
        "scope range for {expected_kind} `{expected_name}` should cover `{expected_decl}`"
    );
}

#[test]
fn enclosing_scope_covers_java_records_enums_constructors_and_annotations() {
    assert_enclosing_scope(
        "src/Point.java",
        "record Point(int x, int y) { int bad = missing; }\n",
        Language::Java,
        "missing",
        "RECORD_DECL",
        "Point",
        "record Point(int x, int y) { int bad = missing; }",
    );

    assert_enclosing_scope(
        "src/Color.java",
        "enum Color { RED; int bad = missing; }\n",
        Language::Java,
        "missing",
        "ENUM_DECL",
        "Color",
        "enum Color { RED; int bad = missing; }",
    );

    assert_enclosing_scope(
        "src/Box.java",
        "class Box { Box() { missing(); } }\n",
        Language::Java,
        "missing",
        "CONSTRUCTOR_DECL",
        "Box",
        "Box() { missing(); }",
    );

    assert_enclosing_scope(
        "src/MyAnno.java",
        "@interface MyAnno { int X = missing; }\n",
        Language::Java,
        "missing",
        "ANNOTATION_DECL",
        "MyAnno",
        "@interface MyAnno { int X = missing; }",
    );
}

#[test]
fn enclosing_scope_covers_kotlin_properties_constructors_companions_and_destructuring() {
    assert_enclosing_scope(
        "src/Props.kt",
        "class C { val answer = missing }\n",
        Language::Kotlin,
        "missing",
        "KT_PROPERTY_DECL",
        "answer",
        "val answer = missing",
    );

    assert_enclosing_scope(
        "src/TopProp.kt",
        "val top = missing\n",
        Language::Kotlin,
        "missing",
        "KT_PROPERTY_DECL",
        "top",
        "val top = missing",
    );

    assert_enclosing_scope(
        "src/Primary.kt",
        "class C(val x: Int = missing)\n",
        Language::Kotlin,
        "missing",
        "KT_PRIMARY_CONSTRUCTOR",
        "constructor",
        "(val x: Int = missing)",
    );

    assert_enclosing_scope(
        "src/Secondary.kt",
        "class C { constructor(x: Int) { missing() } }\n",
        Language::Kotlin,
        "missing",
        "KT_SECONDARY_CONSTRUCTOR",
        "constructor",
        "constructor(x: Int) { missing() }",
    );

    assert_enclosing_scope(
        "src/Companion.kt",
        "class C { companion object { init { missing() } } }\n",
        Language::Kotlin,
        "missing",
        "KT_OBJECT_DECL",
        "Companion",
        "companion object { init { missing() } }",
    );

    assert_enclosing_scope(
        "src/NamedCompanion.kt",
        "class C { companion object Factory { init { missing() } } }\n",
        Language::Kotlin,
        "missing",
        "KT_OBJECT_DECL",
        "Factory",
        "companion object Factory { init { missing() } }",
    );

    assert_enclosing_scope(
        "src/UnnamedObj.kt",
        "class C { object { init { missing() } } }\n",
        Language::Kotlin,
        "missing",
        "KT_CLASS_DECL",
        "C",
        "class C { object { init { missing() } } }",
    );

    assert_enclosing_scope(
        "src/Destruct.kt",
        "class C { fun decode() { val (a, b) = missing } }\n",
        Language::Kotlin,
        "missing",
        "KT_FUN_DECL",
        "decode",
        "fun decode() { val (a, b) = missing }",
    );
}

#[test]
fn agent_indexes_shared_source_and_recovery_once() {
    let source = "class C { int x = missing; }\n";
    let offset = source.find("missing").unwrap() as u32;
    let fd = diag(
        "C.java",
        source,
        Language::Java,
        (offset, offset + 7),
        Diagnostic::new(
            DiagnosticKind::UnresolvedName,
            TextRange::new(offset.into(), (offset + 7).into()),
        ),
    );
    let diagnostics = vec![fd; 64];
    let visits = parse_root("C.java", source, Language::Java)
        .unwrap()
        .descendants()
        .count();
    AGENT_LINE_INDEX_BUILDS.with(|builds| builds.set(0));
    RECOVERY_VISITS.with(|count| count.set(0));
    let out = format_agent(&diagnostics);
    assert_eq!(out.lines().count(), diagnostics.len());
    AGENT_LINE_INDEX_BUILDS.with(|builds| assert_eq!(builds.get(), 1));
    RECOVERY_VISITS.with(|count| assert_eq!(count.get(), visits));
}

#[test]
fn agent_context_distinguishes_the_language_of_shared_text() {
    let source = "class C {}";
    let java = diag(
        "C.java",
        source,
        Language::Java,
        (6, 7),
        Diagnostic::new(
            DiagnosticKind::UnresolvedName,
            TextRange::new(6.into(), 7.into()),
        ),
    );
    let mut kotlin = java.clone();
    kotlin.language = Language::Kotlin;
    let out = format_agent(&[java, kotlin]);
    let values: Vec<serde_json::Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(values[0]["enclosing_scope"]["kind"], "CLASS_DECL");
    assert_eq!(values[1]["enclosing_scope"]["kind"], "KT_CLASS_DECL");
}

#[test]
fn agent_context_is_null_for_a_range_outside_its_source() {
    for (path, source, language) in [
        ("C.java", "class C {}", Language::Java),
        ("C.kt", "class C", Language::Kotlin),
    ] {
        let fd = diag(
            path,
            source,
            language,
            (99, 100),
            Diagnostic::new(
                DiagnosticKind::UnresolvedName,
                TextRange::new(99.into(), 100.into()),
            ),
        );
        let value: serde_json::Value = serde_json::from_str(format_agent(&[fd]).trim()).unwrap();
        for field in ["partial_ast", "enclosing_scope", "recovery"] {
            assert!(value[field].is_null(), "{value}");
        }
    }
}

#[test]
fn indexed_recovery_matches_the_preorder_tree_walk() {
    for (name, source, language) in [
        (
            "A.java",
            "class A { @@@ int x = ; void f( { } }",
            Language::Java,
        ),
        (
            "A.kt",
            "class A { fun f() { val x = -; @@@ } }",
            Language::Kotlin,
        ),
    ] {
        let root = parse_root(name, source, language).unwrap();
        let ranges = recovery_ranges(&root);
        assert!(
            root.descendants()
                .any(|node| node.kind() == SyntaxKind::ERROR)
        );
        for offset in 0..=source.len() as u32 {
            let expected = root
                .descendants()
                .filter(|node| node.kind() == SyntaxKind::ERROR)
                .find(|node| {
                    let range = node.text_range();
                    range.contains(offset.into()) || range.end() == offset.into()
                })
                .map(|node| node.text_range());
            let actual = recovery_span(&ranges, TextRange::empty(offset.into())).map(|value| {
                let span = value["range"].as_array().unwrap();
                TextRange::new(
                    (span[0].as_u64().unwrap() as u32).into(),
                    (span[1].as_u64().unwrap() as u32).into(),
                )
            });
            assert_eq!(actual, expected, "{name} at {offset}");
        }
    }
}
