// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constant expressions, guards and locals, read under the types that the walk
//! has recorded so far.

use vlie_hir_queries::{Expr, file_functions};
use vlie_inference_context::InferenceContext;
use vlie_type_model::constant::Constant;
use vlie_type_model::{InferTy, PrimitiveType, Type};

use crate::support::{at, context, java, kotlin};

fn binding_name(ctx: &InferenceContext<'_>, source: &str) -> Option<String> {
    let binding = ctx.resolve_local(at(ctx, source))?;
    Some(ctx.bwsm.body.bindings[binding].name.to_string())
}

/// JLS 15.29. A local without `final` is no constant variable, and a call
/// never is one.
#[test]
fn a_constant_expression_has_its_value() {
    let source = "class A {
        static final int FIELD = 3;
        void f(int x) { final int local = 2; g(1 + FIELD * local, x, f(1), \"a\" + 1, 1 < 2); }
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (source, value) in [
        ("1 + FIELD * local", Some(Constant::Int(7))),
        ("1 < 2", Some(Constant::Boolean(true))),
        ("x", None),
        ("f(1)", None),
    ] {
        assert_eq!(ctx.constant_value(at(&ctx, source)), value, "{source}");
    }
    let text = ctx.constant_value(at(&ctx, "\"a\" + 1"));
    assert!(matches!(text, Some(Constant::String(_))));
}

/// JLS 14.11.1: a guard that is always true restricts nothing.
#[test]
fn a_guard_restricts_unless_it_is_true() {
    let source = "class A { void f(boolean b) { g(true, 1 < 2, false, b); } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    assert!(!ctx.is_restricting_guard(None));
    for (guard, restricts) in [
        ("true", false),
        ("1 < 2", false),
        ("false", true),
        ("b", true),
    ] {
        assert_eq!(
            ctx.is_restricting_guard(Some(at(&ctx, guard))),
            restricts,
            "{guard}"
        );
    }
}

#[test]
fn a_simple_name_leads_to_its_local() {
    let source = "class A {
        int field;
        void f(int x) { int y = x; g(x, y, field, x + 1, this.field); }
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (source, name) in [
        ("x", Some("x")),
        ("y", Some("y")),
        ("field", None),
        ("x + 1", None),
        ("this.field", None),
    ] {
        assert_eq!(binding_name(&ctx, source).as_deref(), name, "{source}");
    }
}

/// An inner declaration hides an outer one in Kotlin.
#[test]
fn a_name_leads_to_the_nearest_local() {
    let (db, file) = kotlin("fun f(x: Int) { g(x); run { val x = 2; h(x) } }");
    let ctx = context(&*db, file, 0);
    let argument = |name: &str| match &ctx.bwsm.body.exprs[crate::support::call_of(&ctx, name)] {
        Expr::Call { args, .. } => ctx.resolve_local(args[0]).expect("a local"),
        _ => unreachable!("a call"),
    };
    assert_ne!(argument("g"), argument("h"));
}

/// JLS 6.3.2 and 14.22: `if (!(o instanceof A a)) { .. }` introduces `a` after
/// it when its block can't complete normally, and a `switch` statement in the
/// block that has no `default` completes unless it is enhanced. Only its
/// selector's type says so: an old `switch` takes no `long`.
#[test]
fn a_pattern_is_in_scope_when_the_switch_before_it_is_enhanced() {
    let source = "class A {
        static final int a = 1;
        int f(Object o, E e) {
            if (!(o instanceof A a)) {
                switch (e) { case E x -> { return 1; } }
            }
            return g(a);
        }
    }
    enum E { ONE }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    let name = at(&ctx, "a");
    assert!(
        ctx.resolve_local(name).is_some(),
        "a pattern label makes the switch enhanced"
    );
}

/// The same walk reads a selector of a boxed or other class type as the type
/// it recorded, and not before.
#[test]
fn the_recorded_type_of_the_selector_makes_a_switch_enhanced() {
    let source = "class A {
        static final int a = 1;
        int f(Object o, A k) {
            if (!(o instanceof A a)) {
                switch (k) { case 2: return 1; }
            }
            return g(a);
        }
    }";
    let (db, file) = java(source);
    let mut ctx = context(&*db, file, 0);
    let (name, selector) = (at(&ctx, "a"), at(&ctx, "k"));
    let class = crate::support::class_of(&ctx, "A", &[]);
    let before = ctx.resolve_local(name);
    ctx.in_progress
        .record_expr(selector, InferTy::Resolved(class));
    let enhanced = ctx.resolve_local(name);
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    ctx.in_progress
        .record_expr(selector, InferTy::Resolved(int));
    let old = ctx.resolve_local(name);
    assert_eq!(
        (before, old),
        (None, None),
        "an old switch without `default` completes"
    );
    assert!(
        enhanced.is_some(),
        "an enhanced switch is exhaustive, so it doesn't complete"
    );
}

/// The constant of a name follows the same rule: a pattern in scope hides the
/// field of its name.
#[test]
fn a_pattern_in_scope_hides_the_constant_of_its_name() {
    let source = "class A {
        static final int a = 1;
        int f(Object o, A k) {
            if (!(o instanceof A a)) {
                switch (k) { case 2: return 1; }
            }
            return g(a);
        }
    }";
    let (db, file) = java(source);
    assert_eq!(file_functions(&*db, file).len(), 2);
    let mut ctx = context(&*db, file, 0);
    let (name, selector) = (at(&ctx, "a"), at(&ctx, "k"));
    assert_eq!(ctx.constant_value(name), Some(Constant::Int(1)));
    let class = crate::support::class_of(&ctx, "A", &[]);
    ctx.in_progress
        .record_expr(selector, InferTy::Resolved(class));
    assert_eq!(ctx.constant_value(name), None);
}
