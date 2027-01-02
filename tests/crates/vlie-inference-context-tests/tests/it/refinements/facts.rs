// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the recorded types of a body say about a compared operand: whether
//! it is surely `null`, and whether it is a `Boolean` that is never `null`.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::{InferenceContext, PendingLocalSmartcast};
use vlie_inference_context::refinements::{is_non_null_bool, is_null_value};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use super::{Needs, Scene, local_named, local_read};
use crate::support::{call_of, context, expr_where, java, kotlin};

/// The class `kotlin.name` with `nullability`.
fn kotlin_class<'db>(db: &'db dyn Db, name: &str, nullability: Nullability) -> Type<'db> {
    let class = FqName::from_segments("kotlin", &[name]);
    let kind = TypeKind::Applied {
        base: TypeId::new(db, DeclOrigin::Bytecode, class),
        args: Box::default(),
        outer: None,
    };
    Type::new(db, kind, nullability)
}

/// The first argument of the first call of `name`.
fn argument_of<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    match &ctx.bwsm.body.exprs[call_of(ctx, name)] {
        Expr::Call { args, .. } => args[0],
        _ => unreachable!("call_of returns a call"),
    }
}

fn record<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>, ty: Type<'db>) {
    ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
}

#[test]
fn only_a_resolved_non_null_boolean_has_two_values() {
    let (db, file) = kotlin("fun f(p: Any?) { use(p) }");
    let db: &dyn Db = db.db();
    let class = |name, nullability| kotlin_class(db, name, nullability);
    let cases = [
        ("Boolean", class("Boolean", Nullability::NotNull), true),
        ("Boolean?", class("Boolean", Nullability::Nullable), false),
        ("Boolean!", class("Boolean", Nullability::Unknown), false),
        (
            "a Java boolean",
            Type::new_primitive(db, PrimitiveType::Boolean),
            true,
        ),
        ("Int", class("Int", Nullability::NotNull), false),
        ("Unit", Type::new_unit(db), false),
        ("an error", Type::new_error(db), false),
        ("Nothing?", Type::null_type(db), false),
    ];
    for (name, ty, expected) in cases {
        let mut ctx = context(db, file, 0);
        let operand = argument_of(&ctx, "use");
        record(&mut ctx, operand, ty);
        assert_eq!(is_non_null_bool(&ctx, operand), expected, "{name}");
    }

    let mut ctx = context(db, file, 0);
    let operand = argument_of(&ctx, "use");
    assert!(!is_non_null_bool(&ctx, operand), "no recorded type");
    let open = ctx.table.fresh_var();
    ctx.in_progress.record_expr(operand, open);
    assert!(!is_non_null_bool(&ctx, operand), "an open variable");
}

#[test]
fn a_null_literal_is_null_in_both_languages() {
    let is_null = |expr: &Expr<'_>| {
        matches!(expr, Expr::Literal(literal)
            if literal.kind == vlie_hir_queries::LiteralKind::Null)
    };
    let (db, file) = kotlin("fun f() { use(null) }");
    let ctx = context(db.db(), file, 0);
    assert!(is_null_value(&ctx, expr_where(&ctx, is_null)));

    let (db, file) = java("class A { void f() { use(null); } }");
    let ctx = context(db.db(), file, 0);
    assert!(is_null_value(&ctx, expr_where(&ctx, is_null)));
}

#[test]
fn a_kotlin_value_is_null_when_its_type_has_no_other_value() {
    let (db, file) = kotlin("fun f(p: Any?) { use(p) }");
    let db: &dyn Db = db.db();
    let null = Type::null_type(db);
    let int = kotlin_class(db, "Int", Nullability::NotNull);
    let nullable_int = kotlin_class(db, "Int", Nullability::Nullable);
    let cases = [
        ("Nothing?", null, true),
        ("Nothing", Type::new_never(db, Nullability::NotNull), false),
        ("Int?", nullable_int, false),
        ("Int", int, false),
        ("an error", Type::new_error(db), false),
    ];
    for (name, ty, expected) in cases {
        let mut ctx = context(db, file, 0);
        let operand = argument_of(&ctx, "use");
        record(&mut ctx, operand, ty);
        assert_eq!(is_null_value(&ctx, operand), expected, "{name}");
    }
}

#[test]
fn a_solved_variable_counts_as_its_type_and_an_open_one_as_none() {
    let (db, file) = kotlin("fun f(p: Any?) { use(p) }");
    let db: &dyn Db = db.db();
    let mut ctx = context(db, file, 0);
    let operand = argument_of(&ctx, "use");
    assert!(!is_null_value(&ctx, operand), "no recorded type");
    let variable = ctx.table.fresh_var();
    ctx.in_progress.record_expr(operand, variable.clone());
    assert!(!is_null_value(&ctx, operand), "an open variable");
    assert!(
        ctx.table
            .unify(db, variable, InferTy::Resolved(Type::null_type(db)))
    );
    assert!(
        is_null_value(&ctx, operand),
        "a variable solved to Nothing?"
    );
}

#[test]
fn a_java_value_is_null_only_as_a_literal() {
    let (db, file) = java("class A { void f(Object p) { use(p); } }");
    let db: &dyn Db = db.db();
    let mut ctx = context(db, file, 0);
    let operand = argument_of(&ctx, "use");
    record(&mut ctx, operand, Type::null_type(db));
    assert!(!is_null_value(&ctx, operand));
}

#[test]
fn a_smart_cast_to_null_that_a_closure_can_break_proves_nothing() {
    let scene = Scene::new("var x = 0\nkeep { x = 1 }\nuse(x!!)");
    let db = scene.db();
    let (owner, x) = local_named(db, scene.function(), "x");
    let mut ctx = scene.context(owner);
    let null = Type::null_type(db);
    // The check waits under the read itself, not under the assertion.
    let operand = argument_of(&ctx, "use");
    let Expr::NotNullAssert(name) = ctx.bwsm.body.exprs[operand] else {
        panic!("an assertion");
    };
    record(&mut ctx, operand, null);
    assert!(is_null_value(&ctx, operand), "no check waits for the read");

    let mut read = local_read(&ctx, name, Needs::SameValue);
    read.narrowed = Some(null);
    ctx.in_progress.pending_local_smartcasts.insert(
        name,
        PendingLocalSmartcast {
            read_expr: name,
            owner,
            binding: x,
            read,
            kind: DiagnosticKind::KCapturedVariableSmartcastImpossible,
            declared: Type::new_error(db),
            narrowed: null,
            recorded_smart_cast: false,
            suppress_diagnostic: false,
        },
    );
    assert!(!is_null_value(&ctx, operand), "the closure writes an Int");

    let closure = expr_where(&ctx, |expr| matches!(expr, Expr::Lambda { .. }));
    ctx.in_place_closures.insert(closure);
    assert!(is_null_value(&ctx, operand), "the closure runs in place");
}
