// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type an expression has as a value, as a receiver and as the target of
//! a safe access, from the one type recorded for it.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::InferenceContext;
use vlie_type_model::{
    CaptureSite, InferTy, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

use crate::support::{at, call_of, class_of, context, expr_where, java, kotlin, open_variable};

fn resolved(ty: InferTy<'_>) -> Type<'_> {
    match ty {
        InferTy::Resolved(ty) => ty,
        other => panic!("{other:?} is no type"),
    }
}

/// The site of the capture that is the one type argument of `ty`.
fn captured_at(ctx: &InferenceContext<'_>, ty: Type<'_>) -> Option<CaptureSite> {
    let TypeKind::Applied { args, .. } = ty.kind(ctx.db) else {
        return None;
    };
    match args[0] {
        TypeArg::Invariant(argument) => match argument.kind(ctx.db) {
            TypeKind::Captured { site, .. } => Some(*site),
            _ => None,
        },
        _ => None,
    }
}

fn expression_site(expr: ExprId<'_>) -> CaptureSite {
    CaptureSite::Expression(expr.into_raw().into_u32())
}

const JAVA: &str = "class Box<T> {
    Box<?> field;
    Box<?> f(Box<?> x, Box<?> y, Box<?>[] many, boolean c) {
        use(x, x.field, this.f(x, y, many, c), (Box<?>) y, c ? x : y, many[0]);
        x = y;
        y.field = x;
        return new Box<Object>();
    }
}";

/// JLS 6.5.6.1, 15.11.1, 15.12.3, 15.16 and 15.26: a variable, a field, an
/// invocation, a cast and an assignment give a captured value. A conditional,
/// an array component and a creation don't.
#[test]
fn a_java_value_is_captured_where_the_language_captures_it() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let wildcard = class_of(&ctx, "Box", &[TypeArg::Star]);
    for (source, captured) in [
        ("x", true),
        ("x.field", true),
        ("this.f(x, y, many, c)", true),
        ("(Box<?>) y", true),
        ("x = y", true),
        ("c ? x : y", false),
        ("many[0]", false),
        ("new Box<Object>()", false),
        ("this", false),
    ] {
        let expr = at(&ctx, source);
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(wildcard));
        assert_eq!(
            resolved(ctx.recorded_ty(expr)),
            wildcard,
            "{source} as recorded"
        );
        let value = captured_at(&ctx, resolved(ctx.expr_ty(expr)));
        assert_eq!(
            value,
            captured.then(|| expression_site(expr)),
            "{source} as a value"
        );
        let receiver = captured_at(&ctx, resolved(ctx.receiver_ty(expr)));
        assert_eq!(
            receiver,
            Some(expression_site(expr)),
            "{source} as a receiver"
        );
    }
}

/// The left operand of `=` is a variable, which keeps its declared type. Its
/// qualifier is a value.
#[test]
fn an_assigned_java_variable_is_not_captured() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let wildcard = class_of(&ctx, "Box", &[TypeArg::Star]);
    let targets: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 2);
    for target in targets {
        ctx.in_progress
            .record_expr(target, InferTy::Resolved(wildcard));
        assert_eq!(resolved(ctx.expr_ty(target)), wildcard);
    }
}

/// An enhanced `for` reads its elements through calls that lowering makes,
/// whose results are values like any invocation's.
#[test]
fn the_elements_of_a_java_loop_are_captured() {
    let source = "class Box<T> {
        void f(Box<Box<?>> all) { for (Box<?> one : all) { one.f(null); } }
    }";
    let (db, file) = java(source);
    let mut ctx = context(&*db, file, 0);
    let wildcard = class_of(&ctx, "Box", &[TypeArg::Star]);
    let steps: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::ForEach { .. }))
        .map(|(id, _)| id)
        .collect();
    assert!(!steps.is_empty());
    for step in steps {
        ctx.in_progress
            .record_expr(step, InferTy::Resolved(wildcard));
        let site = captured_at(&ctx, resolved(ctx.expr_ty(step)));
        assert_eq!(site, Some(expression_site(step)));
    }
}

/// Two reads of one variable have two captures, and one read has one, however
/// often it is asked for.
#[test]
fn each_expression_has_a_capture_of_its_own() {
    let source = "class Box<T> { void f(Box<?> x) { g(x); h(x); } }";
    let (db, file) = java(source);
    let mut ctx = context(&*db, file, 0);
    let wildcard = class_of(&ctx, "Box", &[TypeArg::Star]);
    let argument = |ctx: &InferenceContext<'_>, name| {
        let call = &ctx.bwsm.body.exprs[call_of(ctx, name)];
        match call {
            Expr::Call { args, .. } => args[0].into_raw(),
            _ => unreachable!("a call"),
        }
    };
    let first = ExprId::from_raw(argument(&ctx, "g"));
    let second = ExprId::from_raw(argument(&ctx, "h"));
    for expr in [first, second] {
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(wildcard));
    }
    assert_eq!(resolved(ctx.expr_ty(first)), resolved(ctx.expr_ty(first)));
    assert_ne!(resolved(ctx.expr_ty(first)), resolved(ctx.expr_ty(second)));
}

/// Kotlin captures a projection where a call resolves against it, not where
/// the value is read.
#[test]
fn a_kotlin_value_is_not_captured() {
    let (db, file) = kotlin("fun f(x: Box<*>) { x; g(x) }\nclass Box<T>");
    let mut ctx = context(&*db, file, 0);
    let projected = class_of(&ctx, "Box", &[TypeArg::Star]);
    for source in ["x", "g(x)"] {
        let expr = at(&ctx, source);
        ctx.in_progress
            .record_expr(expr, InferTy::Resolved(projected));
        assert_eq!(resolved(ctx.expr_ty(expr)), projected, "{source}");
        assert_eq!(resolved(ctx.receiver_ty(expr)), projected, "{source}");
    }
}

/// An expression the walk never reached has the error type, in every reading.
#[test]
fn an_expression_without_a_type_has_the_error_type() {
    for is_java in [false, true] {
        let (db, file) = if is_java {
            java("class A { void f(int x) { g(x); } }")
        } else {
            kotlin("fun f(x: Int) { g(x) }")
        };
        let ctx = context(&*db, file, 0);
        let expr = at(&ctx, "x");
        let error = Type::new_error(&*db);
        for reading in [
            ctx.recorded_ty(expr),
            ctx.expr_ty(expr),
            ctx.receiver_ty(expr),
            ctx.access_receiver_ty(at(&ctx, "g(x)"), expr),
        ] {
            assert_eq!(resolved(reading), error, "java: {is_java}");
        }
    }
}

/// A literal keeps its open type until something decides it.
#[test]
fn an_open_literal_stays_open_in_every_reading() {
    let (db, file) = java("class A { void f() { g(1); } }");
    let mut ctx = context(&*db, file, 0);
    let literal = at(&ctx, "1");
    ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    for reading in [
        ctx.recorded_ty(literal),
        ctx.expr_ty(literal),
        ctx.receiver_ty(literal),
        ctx.access_receiver_ty(at(&ctx, "g(1)"), literal),
    ] {
        assert!(matches!(reading, InferTy::IntLiteral));
    }
}

/// `a?.f()` runs `f` on a value only, whatever could be `null` before. The
/// error type and `Nothing?` have no value to speak of.
#[test]
fn a_safe_access_reads_its_receiver_without_null() {
    let (db, file) = kotlin("fun f(a: A?) { a?.g(); a!!.g() }\nclass A");
    let mut ctx = context(&*db, file, 0);
    let safe = *ctx.safe_call_inner.keys().next().expect("the safe call");
    let plain_access = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| (matches!(expr, Expr::Call { .. }) && id != safe).then_some(id))
        .expect("the other call");
    let receiver = at(&ctx, "a");
    let plain = class_of(&ctx, "A", &[]);
    let nullable = plain.with_top_nullability(&*db, Nullability::Nullable);
    let platform = plain.with_top_nullability(&*db, Nullability::Unknown);
    let nothing = Type::new_never(&*db, Nullability::Nullable);
    let error = Type::new_error(&*db);
    for (recorded, without_null) in [
        (nullable, plain),
        (platform, plain),
        (plain, plain),
        (nothing, nothing),
        (error, error),
    ] {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(recorded));
        let safe = resolved(ctx.access_receiver_ty(safe, receiver));
        assert_eq!(safe, without_null, "{recorded:?} before `?.`");
        let plain = resolved(ctx.access_receiver_ty(plain_access, receiver));
        assert_eq!(plain, recorded, "{recorded:?} before `.`");
    }
}

/// What the constraint system has fixed stands for its variable in the value
/// of each later expression. The record keeps the variable.
#[test]
fn a_fixed_variable_is_read_as_its_type() {
    let (db, file) = kotlin("fun f() { g(h()) }");
    let mut ctx = context(&*db, file, 0);
    let (call, argument) = (call_of(&ctx, "g"), call_of(&ctx, "h"));
    let variable = open_variable(&ctx, call);
    let int = Type::new_primitive(&*db, PrimitiveType::Int);
    ctx.in_progress
        .record_expr(argument, InferTy::Resolved(variable));
    assert_eq!(resolved(ctx.expr_ty(argument)), variable);
    let id = ctx.pcla.variable(call, 0);
    assert!(
        ctx.pcla
            .record(&*db, id, Bound::equal(int, BoundSource::Receiver), argument)
    );
    ctx.pcla.complete(&[(id, int)]);
    assert_eq!(resolved(ctx.expr_ty(argument)), int);
    assert_eq!(resolved(ctx.recorded_ty(argument)), variable);
}

/// Inside a callback a member is looked up on what is known of the variable,
/// while its value stays the variable's.
#[test]
fn a_member_of_an_open_variable_is_looked_up_on_its_representative() {
    let (db, file) = kotlin("fun f() { h() }\nclass A");
    let mut ctx = context(&*db, file, 0);
    let receiver = call_of(&ctx, "h");
    let id = InferVarId::new(77);
    let flavour = InferVarFlavour::BuilderReceiver;
    let variable = Type::new(
        &*db,
        TypeKind::InferVar { id, flavour },
        Nullability::NotNull,
    );
    let known = class_of(&ctx, "A", &[]);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(variable));
    ctx.pcla.push_input_view(vec![(id, known)]);
    assert_eq!(resolved(ctx.receiver_ty(receiver)), known);
    assert_eq!(resolved(ctx.expr_ty(receiver)), variable);
    ctx.pcla.pop_input_view();
    assert_eq!(resolved(ctx.receiver_ty(receiver)), variable);
}

/// A Java lambda has no type that captures: its record is its type.
#[test]
fn a_function_type_has_nothing_to_capture() {
    let (db, file) = java("class A { void f(A x) { g(x); } }");
    let mut ctx = context(&*db, file, 0);
    let expr = expr_where(&ctx, |expr| {
        matches!(expr, Expr::LocalRef(_) | Expr::Path(_))
    });
    let plain = class_of(&ctx, "A", &[]);
    ctx.in_progress.record_expr(expr, InferTy::Resolved(plain));
    assert_eq!(resolved(ctx.expr_ty(expr)), plain);
    assert_eq!(resolved(ctx.receiver_ty(expr)), plain);
}
