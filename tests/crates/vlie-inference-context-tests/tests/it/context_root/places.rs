// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places that an expression of a body gives the expressions in it.

use vlie_hir_queries::Expr;
use vlie_inference_context::InferenceContext;

use crate::support::{at, call_of, context, expr_where, java, kotlin, sources, written};

/// `receiver?.member` runs `member` on a value, so the inner access is known
/// by the safe call around it. A chain has one for each link.
#[test]
fn the_access_of_a_safe_call_leads_to_the_safe_call() {
    let (db, file) = kotlin("fun f(a: String?) { a?.length; a?.trim()?.lines(); a!!.trim() }");
    let ctx = context(&*db, file, 0);
    let mut links: Vec<(String, String)> = ctx
        .safe_call_inner
        .iter()
        .map(|(&inner, &outer)| {
            let name = match &ctx.bwsm.body.exprs[inner] {
                Expr::Call { method_name, .. } => method_name.to_string(),
                Expr::FieldAccess { name, .. } => name.to_string(),
                _ => panic!("no access"),
            };
            (name, written(&ctx, outer))
        })
        .collect();
    links.sort();
    let expected = [
        ("length", "a?.length"),
        ("lines", "a?.trim()?.lines()"),
        ("trim", "a?.trim()"),
    ];
    assert_eq!(
        links,
        expected.map(|(name, outer)| (name.to_string(), outer.to_string()))
    );
}

/// JLS 15.12: a qualifier has no target of its own, so a generic call there
/// is resolved alone.
#[test]
fn the_qualifier_of_a_call_is_a_receiver() {
    let source = "class A {
        A next() { return this; }
        A f(A a) { a.next().next(); f(a); return a; }
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 1);
    assert_eq!(sources(&ctx, ctx.call_receivers.clone()), ["a", "a.next()"]);
}

#[test]
fn a_field_access_has_no_call_receiver() {
    let (db, file) = java("class A { A next; A f(A a) { return a.next.next; } }");
    let ctx = context(&*db, file, 0);
    assert!(ctx.call_receivers.is_empty());
}

/// The arguments of each form of invocation (JLS 5.3, 15.9, 15.12, 15.9.5).
#[test]
fn the_arguments_of_calls_and_creations_are_arguments() {
    let source = "class A {
        void f(int a) { f(1); new A(2); new A(3) { void g() {} }; }
        A(int a) {}
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    assert_eq!(sources(&ctx, ctx.call_arguments.clone()), ["1", "2", "3"]);
    assert!(ctx.kotlin_resumable_arguments.is_empty());
}

/// A constructor has no continuation that resumes a postponed argument. In
/// Kotlin a creation is a call like any other until its callee is resolved.
#[test]
fn only_the_arguments_of_a_kotlin_call_can_be_resumed() {
    let source = "open class B(x: Int)\nfun g(x: Int) = x\nfun f() { g(1); object : B(2) {} }";
    let (db, file) = kotlin(source);
    let index = (0..)
        .find(|&index| {
            let ctx = context(&*db, file, index);
            ctx.bwsm
                .body
                .exprs
                .iter()
                .any(|(_, expr)| matches!(expr, Expr::NewAnonymous { .. }))
        })
        .expect("the body of f");
    let ctx = context(&*db, file, index);
    assert_eq!(sources(&ctx, ctx.call_arguments.clone()), ["1", "2"]);
    assert_eq!(sources(&ctx, ctx.kotlin_resumable_arguments.clone()), ["1"]);
}

/// An operator that lowers to a call gives its operand the place of an
/// argument. The operators of the language take no argument.
#[test]
fn the_operand_of_a_kotlin_operator_function_is_an_argument() {
    for (operator, arguments) in [
        ("a + b", &["b"][..]),
        ("a - b", &["b"]),
        ("a[b]", &["b"]),
        ("a in b", &["a"]),
        ("a && b", &[]),
        ("a === b", &[]),
    ] {
        let source = format!("fun f(a: A, b: A) {{ val r = {operator} }}\nclass A");
        let (db, file) = kotlin(&source);
        let ctx = context(&*db, file, 0);
        assert_eq!(
            sources(&ctx, ctx.call_arguments.clone()),
            arguments,
            "{operator}"
        );
        assert!(ctx.kotlin_resumable_arguments.is_empty(), "{operator}");
    }
}

/// Java has no operator functions, so an operand is no argument.
#[test]
fn the_operand_of_a_java_operator_is_no_argument() {
    let (db, file) = java("class A { int f(int[] a, int b) { return a[b] + b; } }");
    let ctx = context(&*db, file, 0);
    assert!(ctx.call_arguments.is_empty());
}

fn is_target(ctx: &InferenceContext<'_>, source: &str) -> bool {
    ctx.is_assignment_target(at(ctx, source))
}

/// JLS 15.26: the left operand names a variable and has no value.
#[test]
fn only_the_left_operand_of_an_assignment_is_written() {
    let source = "class A { int x; void f(A a, int y) { a.x = y; y = 1; } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    assert!(is_target(&ctx, "a.x"));
    assert!(!is_target(&ctx, "a"));
    let values: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(id, _)| ctx.is_assignment_target(*id))
        .map(|(id, _)| written(&ctx, id))
        .collect();
    assert_eq!(values, ["a.x", "y"]);
}

/// `x += 1`, `x++` and `--x` read the variable before they write it.
#[test]
fn an_update_reads_its_operand() {
    for update in ["x += 1", "x++", "x--", "++x", "--x"] {
        let (db, file) = java(&format!("class A {{ void f(int x) {{ {update}; }} }}"));
        let ctx = context(&*db, file, 0);
        assert!(!is_target(&ctx, "x"), "{update}");
    }
}

/// An annotation stands before the target that it annotates: each layer is
/// written, however many there are.
#[test]
fn an_annotated_target_is_written_with_all_its_annotations() {
    let source = "fun f() { var x = 1; @A @B x = 2 }\nannotation class A\nannotation class B";
    let (db, file) = kotlin(source);
    let ctx = context(&*db, file, 0);
    let Expr::Assign { target, .. } =
        ctx.bwsm.body.exprs[expr_where(&ctx, |expr| matches!(expr, Expr::Assign { .. }))]
    else {
        panic!("an assignment");
    };
    assert!(ctx.is_assignment_target(target));
    let mut layer = target;
    while let Expr::Annotated { expr, .. } = ctx.bwsm.body.exprs[layer] {
        assert!(ctx.is_assignment_target(expr));
        layer = expr;
    }
    assert!(matches!(
        ctx.bwsm.body.exprs[layer],
        Expr::LocalRef(_) | Expr::Path(_)
    ));
}

/// JLS 15.25.3 and 15.28.1: an operand of a poly conditional and a result of
/// a poly `switch` have the target of the whole expression.
#[test]
fn the_operands_of_a_java_poly_argument_are_arguments() {
    let source = "class A { void f(boolean c, int k, Object o) {
        f(c, k, c ? a() : c ? b() : d());
        f(c, k, switch (k) { case 0 -> e(); case 1 -> { yield g(); } default -> throw h(); });
    } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    let arguments = sources(&ctx, ctx.call_arguments.clone());
    for operand in ["a()", "b()", "d()", "e()", "g()"] {
        assert!(arguments.contains(&operand.to_string()), "{operand}");
    }
    assert!(
        !arguments.contains(&"h()".to_string()),
        "a thrown value is no result"
    );
    let condition = call_of(&ctx, "f");
    assert!(!ctx.call_arguments.contains(&condition));
}

/// The branches of each Kotlin form of an argument share its target. Only the
/// value of a block does, not its other statements.
#[test]
fn the_branches_of_a_kotlin_argument_are_arguments() {
    for (argument, operands) in [
        ("if (c) a() else b()", &["a()", "b()"][..]),
        ("if (c) { d(); a() } else b()", &["a()", "b()"]),
        ("when (k) { 1 -> a(); else -> b() }", &["a()", "b()"]),
        (
            "try { a() } catch (e: E) { b() } finally { d() }",
            &["a()", "b()"],
        ),
        ("a() ?: b()", &["a()", "b()"]),
        ("(a() ?: if (c) b() else d())", &["a()", "b()", "d()"]),
        ("@S a()", &["a()"]),
    ] {
        let source = format!("fun f(c: Boolean, k: Int) {{ f({argument}) }}");
        let (db, file) = kotlin(&source);
        let ctx = context(&*db, file, 0);
        let calls: Vec<String> = sources(&ctx, ctx.call_arguments.clone())
            .into_iter()
            .filter(|source| ["a()", "b()", "d()"].contains(&source.as_str()))
            .collect();
        assert_eq!(calls, operands, "{argument}");
    }
}

/// An `if` without `else` is no expression and has no result to give.
#[test]
fn a_branch_without_an_alternative_shares_no_target() {
    let (db, file) = kotlin("fun f(c: Boolean) { f(if (c) a()) }");
    let ctx = context(&*db, file, 0);
    assert_eq!(sources(&ctx, ctx.call_arguments.clone()), ["if (c) a()"]);
}

/// Java has neither `?:` with one operand nor a value of `try`: what has no
/// poly form there shares nothing.
#[test]
fn a_java_cast_shares_no_target_with_its_operand() {
    let (db, file) = java("class A { void f(Object o) { f((Object) a()); } }");
    let ctx = context(&*db, file, 0);
    assert_eq!(sources(&ctx, ctx.call_arguments.clone()), ["(Object) a()"]);
}
