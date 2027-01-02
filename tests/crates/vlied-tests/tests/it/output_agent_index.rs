// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;

use rowan::TextRange;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;
use vlied_output::FileDiagnostic;
use vlied_output::agent::{RecoveryIndex, format_agent, parse_root};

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
    let out = format_agent(&diagnostics);
    let lines: Vec<serde_json::Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid JSON line"))
        .collect();
    assert_eq!(lines.len(), diagnostics.len());
    for entry in &lines {
        assert_eq!(entry["file"], "C.java");
        assert_eq!(entry["range"]["start"]["line"], 0);
        assert_eq!(entry["enclosing_scope"]["kind"], "CLASS_DECL");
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
        let ranges = RecoveryIndex::new(&root);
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
            let actual = ranges.span(TextRange::empty(offset.into())).map(|value| {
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
