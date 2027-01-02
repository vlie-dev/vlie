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

#[test]
fn duplicate_label_handles_triple_nesting_anonymous_functions_and_lambda_boundaries() {
    for (source, expected) in [
        (
            "fun f() { a@ while (true) { a@ while (true) { a@ while (true) {} } } }",
            &["a", "a"][..],
        ),
        (
            "val g = fun() { dup@ while (true) { dup@ for (i in xs) {} } }",
            &["dup"],
        ),
        // Labeled lambdas stop the walk and do not clash with outer labels.
        (
            "fun f() { tag@ while (true) { run tag@{ tag@ while (true) {} } } }",
            &[],
        ),
        // A nested function resets the scope; duplicate inside the nested function is
        // still reported independently by its own visit.
        (
            "fun outer() { a@ while (true) { fun inner() { a@ while (true) { a@ while (true) {} } } } }",
            &["a"],
        ),
        // Sequential blocks reusing the same label name are legal.
        (
            "fun f() { a@ while (true) { b@ while (true) {} }; a@ while (true) { b@ while (true) {} } }",
            &[],
        ),
    ] {
        super::assert_ranges(source, DiagnosticKind::KDuplicateLabel, expected);
    }
}

#[test]
fn loop_jump_target_covers_annotated_labels_nested_loops_and_boundaries() {
    use DiagnosticKind as D;

    for (source, expected) in [
        // Annotated labeled loop resolves properly for both break and continue.
        (
            "fun f() { outer@ @Ann while (true) { inner@ for (i in xs) { break@outer; continue@inner } } }",
            &[][..],
        ),
        // Do-while allows both break and continue in body and condition.
        (
            "fun f() { loop@ do { continue@loop } while (break@loop) }",
            &[],
        ),
        // While condition and for iterable are outside their own loop,
        // but can still target an enclosing outer loop.
        ("fun f() { while (true) { while (break) {} } }", &[]),
        (
            "fun f() { outer@ while (true) { for (x in continue@outer) {} } }",
            &[],
        ),
        (
            "fun f() { for (x in break) {} }",
            &[(D::KBreakOutsideLoop, "break")][..],
        ),
        (
            "fun f() { while (continue) {} }",
            &[(D::KContinueOutsideLoop, "continue")],
        ),
        // Crossing class body, object literal body, getter, setter, anonymous fun, or nested fun.
        (
            "fun f() { while (true) { class Local { init { break } } } }",
            &[(D::KNonLocalBreakInNonInlineLambda, "break")],
        ),
        (
            "fun f() { while (true) { val o = object { init { continue } } } }",
            &[(D::KNonLocalContinueInNonInlineLambda, "continue")],
        ),
        (
            "fun f() { loop@ while (true) { fun g() { break@loop; continue@loop } } }",
            &[
                (D::KNonLocalBreakInNonInlineLambda, "break@loop"),
                (D::KNonLocalContinueInNonInlineLambda, "continue@loop"),
            ],
        ),
        // Object literal supertype constructor argument is outside KT_CLASS_BODY, so it can target the loop.
        (
            "fun f() { while (true) { val o = object : Base(break) {} } }",
            &[],
        ),
        // Crossing a lambda stays silent here (flow analysis decides inline vs non-inline).
        (
            "fun f() { loop@ while (true) { run { break@loop; continue@loop } } }",
            &[],
        ),
        // Non-loop labels on if, when, call, and across nested fun report KNotALoopLabel.
        (
            "fun f() { while (true) { tag@ if (true) { break@tag } } }",
            &[(D::KNotALoopLabel, "break@tag")],
        ),
        (
            "fun f() { tag@ when (x) { else -> while (true) { continue@tag } } }",
            &[(D::KNotALoopLabel, "continue@tag")],
        ),
        (
            "fun f() { block@ run { fun g() { while (true) { break@block } } } }",
            &[(D::KNotALoopLabel, "break@block")],
        ),
        // Undefined label inside a loop reports KUndefinedLabel for both break and continue.
        (
            "fun f() { while (true) { continue@nope } }",
            &[(D::KUndefinedLabel, "continue@nope")],
        ),
        // Outside any loop, even a labeled jump reports OutsideLoop.
        (
            "fun f() { break@nope; continue@nope }",
            &[
                (D::KBreakOutsideLoop, "break@nope"),
                (D::KContinueOutsideLoop, "continue@nope"),
            ],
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
fn return_label_target_distinguishes_function_and_non_function_labels() {
    for (source, expected) in [
        // Non-function labeled targets: do-while, if, when, call.
        (
            "fun f() { loop@ do { return@loop } while (false) }",
            &["@loop"][..],
        ),
        ("fun f() { tag@ if (true) { return@tag } }", &["@tag"]),
        (
            "fun f() { tag@ when (x) { else -> return@tag } }",
            &["@tag"],
        ),
        ("fun f() { tag@ run { return@tag } }", &["@tag"]),
        // Valid function targets: named fun, labeled lambda, labeled anonymous fun,
        // annotated/parenthesized labeled lambda, and implicit call label.
        ("fun f() { return@f }", &[]),
        ("fun f() { val g = tag@ fun() { return@tag } }", &[]),
        ("fun f() { run (tag@ { return@tag }) }", &[]),
        ("fun f() { run { return@run } }", &[]),
        ("fun f() { xs.filter { return@filter true } }", &[]),
        // Outer function across nested fun is OuterFunction, not NotAFunction.
        ("fun outer() { fun inner() { return@outer } }", &[]),
        // Unlabeled return, break, continue, and unknown label are ignored by this check.
        ("fun f() { while (true) { break; continue }; return }", &[]),
        ("fun f() { return@unknown }", &[]),
    ] {
        super::assert_ranges(source, "KReturnLabelTarget", expected);
    }
}

#[test]
fn label_checks_apply_in_kotlin_scripts() {
    super::assert_script_ranges(
        "fun f() { a@ while (true) { a@ while (true) {} } }",
        DiagnosticKind::KDuplicateLabel,
        &["a"],
    );
    super::assert_script_ranges("break", DiagnosticKind::KBreakOutsideLoop, &["break"]);
    super::assert_script_ranges(
        "continue",
        DiagnosticKind::KContinueOutsideLoop,
        &["continue"],
    );
    super::assert_script_ranges(
        "loop@ while (true) { return@loop }",
        DiagnosticKind::KNotAFunctionLabel,
        &["@loop"],
    );
}

#[test]
fn nested_loops_backticked_labels_and_active_scope_pop_order() {
    use DiagnosticKind as D;

    // Popping an inner label must keep outer active labels alive for subsequent duplicates.
    super::assert_ranges(
        "fun f() { outer@ while (true) { inner@ while (true) {}; outer@ for (i in xs) {} } }",
        D::KDuplicateLabel,
        &["outer"],
    );

    // Backticked duplicate labels are compared by their unquoted identifier name.
    super::assert_ranges(
        "fun f() { `my loop`@ while (true) { `my loop`@ while (true) {} } }",
        D::KDuplicateLabel,
        &["`my loop`"],
    );

    // Triple-nested loops targeting outermost, middle, and innermost loops with both break and continue.
    for (source, expected) in [
        (
            "fun f() { a@ while (true) { b@ for (i in xs) { c@ do { break@a; continue@b; break@c } while (continue@a) } } }",
            &[][..],
        ),
        // Backticked loop label resolved for break/continue.
        (
            "fun f() { `outer loop`@ while (true) { break@`outer loop` } }",
            &[],
        ),
        // Backticked loop label rejected for return@.
        (
            "fun f() { `outer loop`@ while (true) { return@`outer loop` } }",
            &[],
        ),
    ] {
        super::assert_ranges(source, "KLoopJumpTarget", expected);
    }

    // Backticked non-function label triggers KNotAFunctionLabel on return@.
    super::assert_ranges(
        "fun f() { `outer loop`@ while (true) { return@`outer loop` } }",
        D::KNotAFunctionLabel,
        &["@`outer loop`"],
    );

    // Shadowing a loop label with an inner labeled lambda lets `return@same` target the lambda.
    super::assert_ranges(
        "fun f() { same@ while (true) { run same@{ return@same } } }",
        D::KNotAFunctionLabel,
        &[],
    );
}
