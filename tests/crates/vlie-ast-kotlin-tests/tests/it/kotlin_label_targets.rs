// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ast_kotlin::labels::{ReturnTarget, return_target, used_label};
use vlie_syntax::parser::AstNode;
use vlie_syntax_kind::SyntaxKind;

/// What the only `return@label` of `source` returns from: the kind of the
/// function, or the other targets by name.
fn target(source: &str) -> String {
    let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
    let jump = parse
        .tree()
        .syntax()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_JUMP_EXPR)
        .expect("the source has a return");
    let label = jump
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_LABEL)
        .and_then(|l| used_label(&l))
        .expect("the return has a label");
    match return_target(&jump, &label) {
        ReturnTarget::Function(function) => format!("{:?}", function.kind()),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_lambda_answers_to_the_call_it_is_an_argument_of() {
    for source in [
        "fun f() { run { return@run } }",
        "fun f() { x.run { return@run } }",
        "fun f() { x?.run { return@run } }",
        "fun f() { run(1) { return@run } }",
        "fun f() { run<Int> { return@run } }",
        "fun f() { run<Int>(1) { return@run } }",
        "fun f() { run(b = { return@run }) }",
        "fun f() { run(({ return@run })) }",
        "fun f() { 1 run { return@run } }",
        "fun f() { `run` { return@run } }",
        "fun f() { run(if (c) { { return@run } } else null) }",
    ] {
        assert_eq!(target(source), "KT_LAMBDA_EXPR", "{source}");
    }
    assert_eq!(
        target("fun f() { run(fun() { return@run }) }"),
        "KT_ANONYMOUS_FUN_EXPR"
    );
}

#[test]
fn a_label_replaces_the_name_of_the_call() {
    assert_eq!(target("fun f() { run l@{ return@l } }"), "KT_LAMBDA_EXPR");
    assert_eq!(
        target("val f = l@ fun() { return@l }"),
        "KT_ANONYMOUS_FUN_EXPR"
    );
    assert_eq!(target("fun f() { run l@{ return@run } }"), "Unresolved");
}

#[test]
fn a_function_answers_to_its_name_from_the_lambdas_in_it() {
    assert_eq!(target("fun f() { run { return@f } }"), "KT_FUN_DECL");
    assert_eq!(target("fun f() { l@ fun g() { return@l } }"), "KT_FUN_DECL");
}

#[test]
fn a_return_leaves_one_function_only() {
    for source in [
        "fun f() { fun g() { return@f } }",
        "fun f() { val g = fun() { return@f } }",
        "fun f() { object { init { return@f } } }",
    ] {
        assert_eq!(target(source), "OuterFunction", "{source}");
    }
}

#[test]
fn a_label_on_anything_else_names_no_function() {
    for source in [
        "fun f() { l@ while (true) { return@l } }",
        "fun f() { l@ run { return@l } }",
    ] {
        assert_eq!(target(source), "NotAFunction", "{source}");
    }
}

#[test]
fn operators_and_unnamed_functions_give_no_label() {
    for source in [
        "fun f() { 1 + { return@plus } }",
        "val p: Int get() { run { return@p 1 } }",
        "class K { init { run { return@K } } }",
        "fun f() { (run) { return@run } }",
        "fun f() { run(1)(2) { return@run } }",
    ] {
        assert_eq!(target(source), "Unresolved", "{source}");
    }
}

#[test]
fn label_names_are_unquoted_and_missing_names_are_absent() {
    use vlie_ast_kotlin::labels::defined_label;
    use vlie_syntax::parser::{ParseMode, SyntaxNode, VlieLang};
    let parsed = vlie_ast_kotlin::parse_kotlin(
        "fun f() { `my label`@ { return@`my label` } }",
        ParseMode::Full,
    );
    assert!(parsed.ok(), "{:?}", parsed.errors());
    let tree = parsed.tree();
    let labeled = tree
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_LABELED_EXPR)
        .unwrap();
    let label = labeled
        .descendants()
        .find(|node| node.kind() == SyntaxKind::KT_LABEL)
        .unwrap();
    assert_eq!(defined_label(&labeled).as_deref(), Some("my label"));
    assert_eq!(used_label(&label).as_deref(), Some("my label"));
    let mut builder = rowan::GreenNodeBuilder::new();
    builder.start_node(VlieLang::kind_to_raw(SyntaxKind::KT_LABEL));
    builder.finish_node();
    let missing = SyntaxNode::new_root(builder.finish());
    assert_eq!(used_label(&missing), None);
    assert_eq!(defined_label(&missing), None);
    assert_eq!(return_target(&missing, "missing"), ReturnTarget::Unresolved);
}

#[test]
fn implicit_labels_stop_at_function_and_receiver_boundaries() {
    use vlie_syntax::parser::ParseMode;
    let parsed =
        vlie_ast_kotlin::parse_kotlin("fun f() { run { { return@run } } }", ParseMode::Full);
    let tree = parsed.tree();
    let lambdas: Vec<_> = tree
        .syntax()
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_LAMBDA_EXPR)
        .collect();
    let jump = tree
        .syntax()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::KT_JUMP_EXPR)
        .unwrap();
    assert_eq!(
        return_target(&jump, "run"),
        ReturnTarget::Function(lambdas[0].clone())
    );
    assert_eq!(
        target("fun f() { run { (fun() { { return@run } })() } }"),
        "OuterFunction"
    );
    for source in [
        "fun f() { run({ return@run }()) }",
        "fun f() { { return@run } run 1 }",
    ] {
        assert_eq!(target(source), "Unresolved", "{source}");
    }
}

#[test]
fn returns_crossing_accessors_constructors_and_classes_are_outer() {
    for source in [
        "fun f() { class C { val p:Int get() { return@f 1 } } }",
        "fun f() { class C { var p=0; set(v) { return@f } } }",
        "fun f() { class C { constructor() { return@f } } }",
        "fun f() { class C { val p = run { return@f } } }",
    ] {
        assert_eq!(target(source), "OuterFunction", "{source}");
    }
    for source in [
        "fun f() { val p = label@ ({ return@label }) }",
        "fun f() { val p = label@ @A { return@label } }",
    ] {
        assert_eq!(target(source), "KT_LAMBDA_EXPR", "{source}");
    }
}
