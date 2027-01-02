// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deep Java and Kotlin analysis across the language-specific registries.

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{WalkStep, file_functions, function_body, walk_body};
use vlie_runtime::depth;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

/// The stack the Rust runtime gives a spawned thread by default. The test
/// sets it outright, so `RUST_MIN_STACK` can't widen it.
const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

#[test]
fn deep_analysis_of_nested_java_on_the_default_stack() {
    // Each unbraced loop wraps its body in three HIR expressions.
    let nesting = depth::MAX_DEPTH as usize * 3 / 4;
    let prefix = format!(
        "public class C {{ public C(boolean c) {{ int unset; {}",
        "while (c) ".repeat(nesting),
    );
    let source = format!(
        "{prefix}{{ var v; Nope n = null; int d = 1 / 0; unset++; open(); }} }} public void open() {{}} }}"
    );
    check_deep_analysis(
        Language::Java,
        &source,
        prefix.len(),
        [
            (DiagnosticKind::JVarWithoutInitializer, "v"),
            (DiagnosticKind::UnresolvedTypeRef, "Nope"),
            (DiagnosticKind::DivisionByConstantZero, "0"),
            (DiagnosticKind::VariableMightNotBeInitialized, "unset"),
        ],
        &[(DiagnosticKind::PossibleThisEscape, "(")],
    );
}

#[test]
fn deep_analysis_of_nested_kotlin_on_the_default_stack() {
    let nesting = depth::MAX_DEPTH as usize * 3 / 4;
    let prefix = format!(
        "fun f(c: Boolean) {{ val unset: Int; {}",
        "while (c) {".repeat(nesting),
    );
    let source = format!(
        "{prefix}this; val d = 1 / 0; unset + 1; break@nope{} }}",
        "}".repeat(nesting),
    );
    check_deep_analysis(
        Language::Kotlin,
        &source,
        prefix.len(),
        [
            (DiagnosticKind::KUndefinedLabel, "break@nope"),
            (DiagnosticKind::KNoThis, "this"),
            (DiagnosticKind::KDivisionByZero, "1 / 0"),
            (DiagnosticKind::KUninitializedVariable, "unset"),
        ],
        &[],
    );
}

/// Run every query — parsing, lowering, and the syntax, semantic, HIR and
/// flow drivers — over `source` on a default-size stack. Each pass must
/// report its `expected` kind once, at the given text past `innermost`, the
/// offset where the deepest block starts. The syntax kind comes from a
/// check that walks the tree, since a lexer finding would survive a walk
/// that stops short.
fn check_deep_analysis(
    language: Language,
    source: &str,
    innermost: usize,
    expected: [(DiagnosticKind, &str); 4],
    extra_hir: &[(DiagnosticKind, &str)],
) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(DEFAULT_THREAD_STACK)
            .spawn_scoped(scope, move || {
                let (mut db, file) = match language {
                    Language::Java => TestDb::single_java(source),
                    _ => TestDb::single_kotlin(source),
                };
                db.seal_workspace();
                enable_all(
                    &mut db,
                    &[
                        DiagnosticKind::DivisionByConstantZero,
                        DiagnosticKind::PossibleThisEscape,
                    ],
                );
                assert_lowered_past_the_depth_limit(db.db(), file, innermost);
                let db = db.db();
                let passes = [
                    vlie_parse_queries::queries::syntax_diagnostics(db, file),
                    vlie_analysis::semantic_diagnostics(db, file),
                    vlie_analysis::hir_diagnostics(db, file),
                    vlie_cfg_queries::file_flow_diagnostics(db, file),
                ];
                for (reported, (kind, text)) in passes.iter().zip(expected) {
                    let found: Vec<_> = reported
                        .iter()
                        .filter(|d| d.kind == kind)
                        .map(|d| {
                            assert!(usize::from(d.range.start()) >= innermost);
                            source[d.range].trim()
                        })
                        .collect();
                    assert_eq!(found, [text], "{kind:?} in {reported:?}");
                }
                for &(kind, text) in extra_hir {
                    let found: Vec<_> = passes[2]
                        .iter()
                        .filter(|d| d.kind == kind)
                        .map(|d| {
                            assert!(usize::from(d.range.start()) >= innermost);
                            source[d.range].trim()
                        })
                        .collect();
                    assert_eq!(found, [text], "{kind:?} in {:?}", passes[2]);
                }
            })
            .expect("spawn the default-stack thread")
            .join()
            .expect("the deep analysis completed");
    });
}

/// Lower every body of `file` and require that the code past `innermost`
/// sits deeper in the HIR than [`depth::MAX_DEPTH`], with no subtree
/// dropped for the depth limit.
fn assert_lowered_past_the_depth_limit(db: &dyn Db, file: SourceFile, innermost: usize) {
    let mut deepest = 0;
    for func in file_functions(db, file) {
        let body = function_body(db, func);
        assert!(body.source_map.diagnostics().is_empty());
        let mut level = 0;
        walk_body(&body.body, |step| match step {
            WalkStep::Enter(node) => {
                level += u32::from(node.as_expr().is_some());
                if let Some(expr) = node.as_expr()
                    && usize::from(
                        body.source_map
                            .expr_range_at(expr, vlie_hir_queries::body_base_offset(db, func))
                            .start(),
                    ) >= innermost
                {
                    deepest = deepest.max(level);
                }
            }
            WalkStep::Exit(node) => level -= u32::from(node.as_expr().is_some()),
        });
    }
    assert!(deepest > depth::MAX_DEPTH, "innermost code is at {deepest}");
}

/// Turn on each diagnostic in `kinds`, which are off by default.
fn enable_all(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        kinds
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}
