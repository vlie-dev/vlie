// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An accessor of the typed AST returns the child it names or nothing: never
//! the child of another slot, also when the child it names is missing or stands
//! in an `ERROR` node.

use vlie_parse_queries::ast::{java, kotlin};
use vlie_parse_queries::{AstNode, ParseMode, SyntaxNode, parse_java, parse_kotlin};

/// The first `N` in a Java method body.
fn in_java<N: AstNode>(statements: &str) -> N {
    let source = format!("class C {{ void m() {{ {statements} }} }}");
    first(parse_java(&source, ParseMode::Full).tree().syntax())
}

/// The first `N` in a Kotlin function body.
fn in_kotlin<N: AstNode>(statements: &str) -> N {
    let source = format!("fun m() {{ {statements} }}");
    first(parse_kotlin(&source, ParseMode::Full).tree().syntax())
}

fn first<N: AstNode>(root: &SyntaxNode) -> N {
    root.descendants()
        .find_map(N::cast)
        .expect("a node of the type")
}

fn text<N: AstNode>(child: Option<N>) -> Option<String> {
    child.map(|child| child.syntax().text().to_string().trim().to_owned())
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

#[test]
fn a_branch_of_a_java_statement_is_not_the_other_one() {
    let both: java::IfStmt = in_java("if (a) b(); else c();");
    assert_eq!(text(both.then_branch()), some("b();"));
    assert_eq!(text(both.else_branch()), some("c();"));

    let no_then: java::IfStmt = in_java("if (a) else c();");
    assert_eq!(text(no_then.then_branch()), None);
    assert_eq!(text(no_then.else_branch()), some("c();"));
}

#[test]
fn the_body_of_a_java_loop_is_not_its_initializer() {
    let declared: java::ForStmt = in_java("for (int i = 0; i < 1; i++) f();");
    assert_eq!(text(declared.local_var_decl()), some("int i = 0"));
    assert_eq!(text(declared.body()), some("f();"));

    let no_initializer: java::ForStmt = in_java("for (;;) f();");
    assert_eq!(text(no_initializer.local_var_decl()), None);
    assert_eq!(text(no_initializer.body()), some("f();"));
}

#[test]
fn an_operand_of_a_java_expression_is_not_the_next_one() {
    let conditional: java::TernaryExpr = in_java("x = a ? : c;");
    assert_eq!(text(conditional.condition()), some("a"));
    assert_eq!(text(conditional.then_branch()), None);
    assert_eq!(text(conditional.else_branch()), some("c"));

    let no_condition: java::AssertStmt = in_java("assert : \"why\";");
    assert_eq!(text(no_condition.condition()), None);
    assert_eq!(text(no_condition.detail()), some("\"why\""));
}

#[test]
fn a_header_expression_of_a_java_loop_is_not_another_one() {
    let texts = |found: Vec<java::Expr>| -> Vec<String> {
        found
            .into_iter()
            .filter_map(|expr| text(Some(expr)))
            .collect()
    };
    let full: java::ForStmt = in_java("for (i = 0, j = 1; i < j; i++, j--) f();");
    assert_eq!(texts(full.inits().collect()), ["i = 0", "j = 1"]);
    assert_eq!(text(full.condition()), some("i < j"));
    assert_eq!(texts(full.updates().collect()), ["i++", "j--"]);

    let update_only: java::ForStmt = in_java("for (;; i++) f();");
    assert_eq!(texts(update_only.inits().collect()), [""; 0]);
    assert_eq!(text(update_only.condition()), None);
    assert_eq!(texts(update_only.updates().collect()), ["i++"]);
}

#[test]
fn a_java_name_with_segments_gives_all_of_them() {
    use java::{HasNameRefs as _, HasQualifier as _, HasType as _};

    let this: java::ThisExpr = in_java("f(a.B.this);");
    assert_eq!(text(this.qualifier()), some("a.B"));
    let super_: java::SuperExpr = in_java("I.super.f();");
    assert_eq!(text(super_.qualifier()), some("I"));
    let qualified: java::ClassType = in_java("a.B<C>.D<E> x;");
    assert_eq!(qualified.name_refs().count(), 3);
    assert_eq!(qualified.type_arg_lists().count(), 2);

    let named: java::ClassLiteralExpr = in_java("f(String.class);");
    assert_eq!(text(named.qualifier()), some("String"));
    let primitive: java::ClassLiteralExpr = in_java("f(int.class);");
    assert_eq!(text(primitive.type_()), some("int"));
}

#[test]
fn a_guard_or_a_body_of_a_java_case_is_no_label() {
    let labels = |found: Vec<java::Expr>| -> usize { found.len() };
    let rule: java::SwitchRule = in_java("switch (o) { case 1, 2 -> 3; }");
    assert_eq!(labels(rule.exprs().collect()), 2);
    assert_eq!(text(rule.body()), some("3"));

    let guarded: java::SwitchRule = in_java("switch (o) { case A a when b -> c; }");
    assert_eq!(labels(guarded.exprs().collect()), 0);
    assert_eq!(text(guarded.guard()), some("b"));
    assert_eq!(text(guarded.body()), some("c"));

    let default: java::SwitchRule = in_java("switch (o) { default -> c; }");
    assert_eq!(labels(default.exprs().collect()), 0);
    assert_eq!(text(default.body()), some("c"));
}

#[test]
fn a_contextual_keyword_of_java_has_an_accessor() {
    let record: java::RecordDecl = in_java("record R(int... a) { }");
    assert_eq!(
        record.record_token().map(|token| token.text().to_owned()),
        some("record")
    );
    let component: java::RecordComponent = in_java("record R(int... a) { }");
    assert!(component.ellipsis_token().is_some());
}

#[test]
fn a_branch_of_a_kotlin_if_is_not_another_part_of_it() {
    let blocks: kotlin::KtIfExpr = in_kotlin("if (a) { b } else c");
    assert_eq!(text(blocks.condition()), some("a"));
    assert_eq!(text(blocks.then_branch()), some("{ b }"));
    assert_eq!(text(blocks.else_branch()), some("c"));

    let assignment: kotlin::KtIfExpr = in_kotlin("if (a) b = 1 else b = 2");
    assert_eq!(text(assignment.then_branch()), some("b = 1"));
    assert_eq!(text(assignment.else_branch()), some("b = 2"));

    let no_then: kotlin::KtIfExpr = in_kotlin("if (a); else c");
    assert_eq!(text(no_then.then_branch()), None);
    assert_eq!(text(no_then.else_branch()), some("c"));

    let no_expression: kotlin::KtIfExpr = in_kotlin("if (a = b) { c }");
    assert_eq!(text(no_expression.condition()), None);
    assert_eq!(text(no_expression.then_branch()), some("{ c }"));
    assert_eq!(text(no_expression.else_branch()), None);

    let no_condition: kotlin::KtIfExpr = in_kotlin("if () b else c");
    assert_eq!(text(no_condition.condition()), None);
    assert_eq!(text(no_condition.then_branch()), some("b"));
    assert_eq!(text(no_condition.else_branch()), some("c"));
}

#[test]
fn the_body_of_a_kotlin_loop_is_not_its_header() {
    let for_: kotlin::KtForStmt = in_kotlin("for (i in xs) { f() }");
    assert_eq!(text(for_.iterable()), some("xs"));
    assert_eq!(text(for_.body()), some("{ f() }"));
    let while_: kotlin::KtWhileStmt = in_kotlin("while (c) { f() }");
    assert_eq!(text(while_.condition()), some("c"));
    assert_eq!(text(while_.body()), some("{ f() }"));
    let do_while: kotlin::KtDoWhileStmt = in_kotlin("do f() while (c)");
    assert_eq!(text(do_while.body()), some("f()"));
    assert_eq!(text(do_while.condition()), some("c"));
    let no_body: kotlin::KtDoWhileStmt = in_kotlin("do while (c)");
    assert_eq!(text(no_body.body()), None);
    assert_eq!(text(no_body.condition()), some("c"));
}

#[test]
fn an_operand_of_a_kotlin_expression_is_not_another_one() {
    let membership: kotlin::KtInExpr = in_kotlin("a in b");
    assert_eq!(text(membership.lhs()), some("a"));
    assert_eq!(text(membership.rhs()), some("b"));
    let index: kotlin::KtIndexExpr = in_kotlin("a[b, c]");
    assert_eq!(text(index.receiver()), some("a"));
    assert_eq!(index.arguments().count(), 2);

    let called_lambda: kotlin::KtCallExpr = in_kotlin("{ 1 }()");
    assert_eq!(text(called_lambda.callee()), some("{ 1 }"));
    assert_eq!(called_lambda.trailing_lambdas().count(), 0);
    let trailing: kotlin::KtCallExpr = in_kotlin("f { 1 }");
    assert_eq!(trailing.trailing_lambdas().count(), 1);
}

#[test]
fn a_kotlin_callee_that_is_no_expression_leaves_the_lambda_in_its_place() {
    for (callee, lambdas) in [
        ("do {} while (true)", "{ 1 }"),
        ("do {} while (true)", "{ 1 } { 2 }"),
        ("do {} while (true)", "l@ { 1 }"),
        ("fun g() {}", "{ 1 }"),
    ] {
        let call: kotlin::KtCallExpr = in_kotlin(&format!("val x = {callee} {lambdas}"));
        let children: Vec<_> = call.syntax().children().map(|child| child.kind()).collect();
        assert_eq!(text(call.callee()), None, "{children:?}");
        assert_eq!(
            call.trailing_lambdas().count(),
            children.len() - 1,
            "{children:?}"
        );
    }
}

#[test]
fn a_type_of_a_kotlin_function_type_is_not_another_one() {
    let extension: kotlin::KtFunctionType = in_kotlin("val f: A.(B) -> C = g");
    assert_eq!(text(extension.receiver()), some("A"));
    assert_eq!(text(extension.return_type()), some("C"));
    let plain: kotlin::KtFunctionType = in_kotlin("val f: (B) -> C = g");
    assert_eq!(text(plain.receiver()), None);
    assert_eq!(text(plain.return_type()), some("C"));
}

#[test]
fn a_kotlin_label_constraint_and_argument_have_their_names() {
    use kotlin::{HasName as _, HasNameRef as _};

    let labeled: kotlin::KtLabeledExpr = in_kotlin("l@ f()");
    assert_eq!(text(labeled.name()), some("l"));
    let label: kotlin::KtLabel = in_kotlin("return@l 1");
    assert_eq!(text(label.name_ref()), some("l"));
    let argument: kotlin::KtValueArg = in_kotlin("f(size = 1)");
    assert_eq!(text(argument.name_ref()), some("size"));
    let constraint: kotlin::KtTypeConstraint = in_kotlin("fun <T> g() where T : A { }");
    assert_eq!(text(constraint.name_ref()), some("T"));
}

#[test]
fn a_kotlin_declaration_keeps_the_modifiers_behind_its_context() {
    let source: kotlin::KtFunDecl = first(
        parse_kotlin("public context(a: A) private fun f() { }", ParseMode::Full)
            .tree()
            .syntax(),
    );
    let lists: Vec<_> = source
        .modifier_lists()
        .map(|list| text(Some(list)))
        .collect();
    assert_eq!(lists, [some("public"), some("private")]);
}
