// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn duplicate_label_walk_keeps_generated_sibling_scopes_independent() {
    let source = format!(
        "fun f() {{ {} }}",
        "loop@ while (true) { loop@ while (true) {} };".repeat(256)
    );
    let diagnostics = check_kotlin(&source, "KDuplicateLabel");
    assert_eq!(diagnostics.len(), 256);
    assert!(
        diagnostics
            .iter()
            .all(|d| d.kind == DiagnosticKind::KDuplicateLabel)
    );
}

#[test]
fn duplicate_label_detected() {
    // Nested same-named label is a genuine duplicate.
    let diags = check_kotlin(
        "fun f() { loop@ while(true) { loop@ for(x in xs) {} } }",
        "KDuplicateLabel",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KDuplicateLabel);
}

#[test]
fn sequential_same_label_ok() {
    // Regression: K19008 false positive — sequential labeled statements with the
    // same name are valid Kotlin; a label is only live inside its labeled statement.
    let diags = check_kotlin(
        "fun f() { loop@ while(true) {}; loop@ for(x in xs) {} }",
        "KDuplicateLabel",
    );
    assert!(diags.is_empty());
}

#[test]
fn sequential_lambda_same_label_ok() {
    // Regression: K19008 false positive — two lambdas passed to `run` with the
    // same explicit label are valid (e.g. `run f@{ return@f "OK" }` twice).
    let diags = check_kotlin(
        "fun f() { val x = f@{ 1 }; val y = f@{ 2 } }",
        "KDuplicateLabel",
    );
    assert!(diags.is_empty());
}

#[test]
fn unique_labels_ok() {
    let diags = check_kotlin(
        "fun f() { outer@ while(true) { inner@ for(x in xs) {} } }",
        "KDuplicateLabel",
    );
    assert!(diags.is_empty());
}

#[test]
fn duplicate_label_ignores_nested_function_scope() {
    let diags = check_kotlin(
        "fun f() { fun g() { loop@ while(true) {} }; loop@ while(true) {} }",
        "KDuplicateLabel",
    );
    assert!(diags.is_empty());
}

#[test]
fn duplicate_label_ignores_nested_lambda_scope() {
    // Regression: K19008 false positive — lambda is a scope boundary; a label
    // defined inside a lambda does not conflict with one of the same name outside.
    let diags = check_kotlin(
        "fun f() { loop@ while(true) { val x = loop@{ 1 } } }",
        "KDuplicateLabel",
    );
    assert!(diags.is_empty());
}

#[test]
fn undefined_label_detected() {
    let diags = check_kotlin(
        "fun f() { while(true) { break@missing } }",
        "KLoopJumpTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
}

#[test]
fn defined_loop_label_ok() {
    let diags = check_kotlin(
        "fun f() { loop@ while(true) { break@loop } }",
        "KLoopJumpTarget",
    );
    assert!(diags.is_empty());
}

#[test]
fn not_a_loop_label_detected() {
    // `block` labels a `run { }` call, not a loop.
    let diags = check_kotlin(
        "fun f() { block@ run { for (i in 1..3) break@block } }",
        "KLoopJumpTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KNotALoopLabel);
}

#[test]
fn undefined_label_ignores_nested_function_definition() {
    let diags = check_kotlin(
        "fun f() { fun g() { target@ while(true) {} }; while(true) { break@target } }",
        "KLoopJumpTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KUndefinedLabel);
}

#[test]
fn return_label_is_not_flagged() {
    // `return@` may use an implicit lambda label; excluded from this check.
    let diags = check_kotlin(
        "fun f() { listOf(1).forEach { return@forEach } }",
        "KLoopJumpTarget",
    );
    assert!(diags.is_empty());
}

#[test]
fn return_at_loop_label_detected() {
    // `loop` labels a `while`, which can never be a `return` target.
    let diags = check_kotlin(
        "fun f() { loop@ while(true) { return@loop } }",
        "KReturnLabelTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
}

#[test]
fn return_at_for_loop_label_detected() {
    let diags = check_kotlin(
        "fun f() { loop@ for (i in 1..3) { return@loop } }",
        "KReturnLabelTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
}

#[test]
fn return_at_loop_label_across_lambda_detected() {
    // The `return@loop` binds to the enclosing loop label even across a lambda
    // boundary — a lambda is not a function-scope boundary for `return@`.
    let diags = check_kotlin(
        "fun f() { loop@ for (i in 1..3) { run { return@loop } } }",
        "KReturnLabelTarget",
    );
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].kind, DiagnosticKind::KNotAFunctionLabel);
}

#[test]
fn return_at_lambda_label_ok() {
    // `outer` labels a lambda, a legal non-local-return target.
    let diags = check_kotlin(
        "fun f() { run outer@{ return@outer } }",
        "KReturnLabelTarget",
    );
    assert!(diags.is_empty());
}

#[test]
fn implicit_return_label_ok() {
    // `return@forEach` uses an implicit lambda label with no explicit `label@`
    // binding; excluded from the sound structural subset.
    let diags = check_kotlin(
        "fun f() { listOf(1).forEach { return@forEach } }",
        "KReturnLabelTarget",
    );
    assert!(diags.is_empty());
}

#[test]
fn break_at_loop_label_not_flagged_by_return_check() {
    // A labeled `break` is `LoopJumpTarget`'s concern, not this check's.
    let diags = check_kotlin(
        "fun f() { loop@ while(true) { break@loop } }",
        "KReturnLabelTarget",
    );
    assert!(diags.is_empty());
}

#[test]
fn incomplete_return_label_is_owned_by_parser() {
    for source in [
        "fun f() { return@ }",
        "fun f() { return }",
        "fun f() { return@missing }",
    ] {
        super::assert_ranges(source, "KReturnLabelTarget", &[]);
    }
    super::assert_ranges(
        "fun f() { loop@ while(true) { return@loop } }",
        "KReturnLabelTarget",
        &["@loop"],
    );
}

#[test]
fn jump_target_stops_at_nested_function_and_accessor_boundaries() {
    use DiagnosticKind as D;
    for (source, expected) in [
        (
            "fun f() { while (true) { val g = fun() { break } } }",
            &[(D::KNonLocalBreakInNonInlineLambda, "break")][..],
        ),
        (
            "fun f() { while (true) { val g = object { val x: Int get() { break } } } }",
            &[(D::KNonLocalBreakInNonInlineLambda, "break")][..],
        ),
        (
            "fun f() { while (true) { val g = object { var x = 0; set(v) { break } } } }",
            &[(D::KNonLocalBreakInNonInlineLambda, "break")][..],
        ),
        ("fun f() { do {} while (break) }", &[][..]),
        (
            "fun f() { while (break) {} }",
            &[(D::KBreakOutsideLoop, "break")][..],
        ),
    ] {
        let diagnostics = check_kotlin(source, "KLoopJumpTarget");
        let actual: Vec<_> = diagnostics
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        assert_eq!(actual, expected, "{source}");
    }
}

#[test]
fn unlabeled_partial_cst_does_not_create_a_duplicate_label() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language, TargetVersions};
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax::parser::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind as K;

    // A real labeled expression always starts with an identifier; the direct
    // check also supports a partial labeled node with no name child.
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(K::KT_FUN_DECL as u16));
    builder.start_node(RawKind(K::KT_LABELED_EXPR as u16));
    builder.token(RawKind(K::AT as u16), "@");
    builder.start_node(RawKind(K::KT_LABELED_EXPR as u16));
    builder.token(RawKind(K::AT as u16), "@");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = vlie_syntax_check_kotlin::all_checks()
        .iter()
        .find(|check| check.name() == "KDuplicateLabel")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    super::assert_ranges(
        "fun f() { loop@ while(true) { loop@ while(true) {} } }",
        "KDuplicateLabel",
        &["loop"],
    );
}
