// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a `super` expression and the call around it write, as the inheritance
//! checks read it.

use vlie_analysis_declarations_kotlin::semantic::receivers::{
    call_suffixes, dot_selector_token, enclosing_classifier, is_super_dot_receiver,
    super_candidates,
};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::Language;
use vlie_item_tree::Name;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

fn tree(source: &str) -> SyntaxNode {
    let (db, file) = TestDb::single_kotlin(source);
    vlie_parse_queries::queries::full_cst(db.db(), file).cst()
}

/// The first node of `kind` in source order.
fn first(root: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    root.descendants().find(|node| node.kind() == kind)
}

/// The member access on `super` in `expression`, as a property's value.
fn super_dot(expression: &str) -> SyntaxNode {
    let root = tree(&format!("class C {{ val x = {expression} }}"));
    first(&root, SyntaxKind::KT_SUPER_EXPR)
        .and_then(|node| node.parent())
        .filter(|parent| parent.kind() == SyntaxKind::KT_DOT_EXPR)
        .unwrap_or_else(|| panic!("no member of super in {expression}"))
}

/// Parentheses and trailing lambdas are suffixes of one call, and a call that
/// only contains the access is another one.
#[test]
fn the_suffixes_of_a_call_are_its_arguments_and_its_lambdas() {
    for (expression, arguments, lambdas) in [
        ("super.f()", &[][..], 0),
        ("super.f(1)", &["1"], 0),
        ("super.f(1, b = 2, *c)", &["1", "b = 2", "*c"], 0),
        ("super.f { }", &[], 1),
        ("super.f(1) { }", &["1"], 1),
        ("super.f({ }) { }", &["{ }"], 1),
        ("super.f(1) @A { }", &["1"], 1),
        ("super.f(1) l@ { }", &["1"], 1),
        ("super.f<Int>()", &[], 0),
        ("super.f<Int>(1)", &["1"], 0),
        ("super.f<Int> { }", &[], 1),
        ("super.f<Int>(1) { }", &["1"], 1),
        ("super.f(g(2))", &["g(2)"], 0),
    ] {
        let suffixes = call_suffixes(&super_dot(expression))
            .unwrap_or_else(|| panic!("no call in {expression}"));
        let written: Vec<String> = suffixes
            .value_args()
            .iter()
            .map(|argument| argument.text().to_string().trim().to_string())
            .collect();
        assert_eq!(written, arguments, "the arguments of {expression}");
        assert_eq!(
            suffixes.trailing_lambdas(),
            lambdas,
            "the trailing lambdas of {expression}"
        );
    }
}

#[test]
fn an_access_that_is_no_callee_has_no_suffixes() {
    for expression in [
        "super.p",
        "g(super.p)",
        "g { super.p }",
        "super.p.g(1)",
        "super.p + g(1)",
        "super.p[1]",
        "(super.p)(1)",
    ] {
        assert!(
            call_suffixes(&super_dot(expression)).is_none(),
            "{expression} doesn't call the member"
        );
    }
}

/// `super` is the receiver of an access only as its first part.
#[test]
fn super_is_a_receiver_only_before_the_dot() {
    for (expression, receiver) in [
        ("super.f()", true),
        ("super.p", true),
        ("super<A>.p", true),
        ("super@C.p", true),
        ("super.p.q", true),
        ("super", false),
        ("super?.p", false),
        ("g(super)", false),
        ("x.super", false),
    ] {
        let root = tree(&format!("class C {{ val x = {expression} }}"));
        let found = first(&root, SyntaxKind::KT_SUPER_EXPR);
        assert_eq!(
            found.is_some_and(|node| is_super_dot_receiver(&node)),
            receiver,
            "{expression}"
        );
    }
}

#[test]
fn the_selector_is_the_name_after_the_dot() {
    for (expression, selector) in [
        ("super.p", Some("p")),
        ("super.f(a)", Some("f")),
        ("super.`a b`", Some("`a b`")),
        ("super<A>.p", Some("p")),
        ("super@C.p", Some("p")),
        ("super.p.q", Some("p")),
        ("super.", None),
    ] {
        let dot = super_dot(expression);
        let found = dot_selector_token(&dot).map(|token| token.text().to_string());
        assert_eq!(found.as_deref(), selector, "{expression}");
    }
}

/// The header of a class, its supertypes and its constructor arguments, is
/// outside its body, and a label passes every class that it doesn't name.
#[test]
fn super_belongs_to_the_class_whose_body_holds_it() {
    for (source, class) in [
        ("class C { val x = super.p }", Some("class C")),
        ("object O { val x = super.p }", Some("object O")),
        ("class C { val x = { super.p } }", Some("class C")),
        ("class C { class D { val x = super.p } }", Some("class D")),
        (
            "class C { val x = object { val y = super.p } }",
            Some("object {"),
        ),
        (
            "class C { fun f() { class D : B(super.p) } }",
            Some("class C"),
        ),
        (
            "class C { val x = object : B(super.p) {} }",
            Some("class C"),
        ),
        (
            "class C { inner class D { val x = super@C.p } }",
            Some("class C"),
        ),
        (
            "class C { inner class D { val x = super@D.p } }",
            Some("inner class D"),
        ),
        ("class C { inner class D { val x = super@E.p } }", None),
        (
            "class C { val x = object { val y = super@C.p } }",
            Some("class C"),
        ),
        ("class `C D` { val x = super@`C D`.p }", Some("class `C D`")),
        ("class C { val x = super@`C`.p }", Some("class C")),
        ("class C : B(super.p)", None),
        ("class C : B(super@C.p)", None),
        ("val x = super.p", None),
        ("fun C.f() { super@C.p }", None),
    ] {
        let node = first(&tree(source), SyntaxKind::KT_SUPER_EXPR)
            .unwrap_or_else(|| panic!("no super in {source}"));
        let found =
            enclosing_classifier(&node).map(|class| class.text().to_string().trim().to_string());
        match class {
            Some(start) => assert!(
                found.as_ref().is_some_and(|text| text.starts_with(start)),
                "{source}: {start} isn't the start of {found:?}"
            ),
            None => assert_eq!(found, None, "{source}"),
        }
    }
}

/// Whether the member is called selects the supertypes that an access can reach,
/// in written order. An interface doesn't implement the methods of `Any`, which
/// the name and the number of arguments tell, trailing lambdas included.
#[test]
fn the_candidates_have_the_member_that_is_accessed() {
    const TYPES: &str = "package p
class Value
interface A { fun f() {}\n val v: Value get() = Value() }
interface B { fun f() {}\n fun v() {} }
interface Bare { override fun toString(): String\n override fun equals(other: Any?): Boolean }
";
    for (header, expression, member, expected) in [
        ("A, B", "super.f()", "f", &["A", "B"][..]),
        ("B, A", "super.f()", "f", &["B", "A"]),
        ("A, B", "super.f(1)", "f", &["A", "B"]),
        ("A, B", "super.v", "v", &["A"]),
        ("A, B", "super.v()", "v", &["B"]),
        ("A, B", "super.gone()", "gone", &[]),
        ("A", "super.gone()", "gone", &["A"]),
        ("A, Gone", "super.f()", "f", &["A"]),
        ("Gone", "super.f()", "f", &[]),
        ("Bare", "super.toString()", "toString", &[]),
        ("Bare", "super.toString(1)", "toString", &["Bare"]),
        ("Bare", "super.toString { }", "toString", &["Bare"]),
        ("Bare", "super.equals(1)", "equals", &[]),
        ("Bare", "super.equals { }", "equals", &[]),
        ("Bare", "super.equals()", "equals", &["Bare"]),
        ("Bare", "super.equals(1) { }", "equals", &["Bare"]),
        ("Bare", "super.equals", "equals", &["Bare"]),
    ] {
        let mut db = TestDb::new();
        let source = format!("{TYPES}class C : {header} {{ fun own() {{ {expression} }} }}");
        let (file, _) = db.add_file_at("p/C.kt", &source, Language::Kotlin);
        db.seal_workspace();
        let cx = SemanticContext::new(db.db(), file);
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let node = first(&root, SyntaxKind::KT_SUPER_EXPR).expect("a super expression");
        let class = enclosing_classifier(&node).expect("a class around it");
        let dot = node.parent().expect("a member access");
        let found: Vec<String> = super_candidates(&cx, &class, &dot, &Name::new(member))
            .into_iter()
            .map(|class| class.fqn(db.db()).class_path.join("."))
            .collect();
        assert_eq!(found, expected, "{expression} in a class of {header}");
    }
}
