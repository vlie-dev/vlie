// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every table that holds types publishes them with the variables solved and
//! without the captures of one invocation.

use vlie_hir_queries::{
    BindingId, ExprId, InferenceResult, ParameterlessLambda, PatId, ScopeIdx, TypeRefSource,
};
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_context::state::ImplicitIt;
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{argument, boxed, int, java, kotlin, local, pattern, solve};
use crate::support::{
    at, call_of, class_id, class_of, context, finished, open_variable, receiver_capture,
};

/// What the tables of the body below are keyed by.
#[derive(Copy, Clone)]
struct Keys<'db> {
    /// A call whose first type argument the tests solve or leave open.
    solved: ExprId<'db>,
    call: ExprId<'db>,
    argument: ExprId<'db>,
    write: ExprId<'db>,
    lambda: ExprId<'db>,
    scope: ScopeIdx<'db>,
    binding: BindingId<'db>,
    pat: PatId<'db>,
}

const KOTLIN: &str = "fun f(p: Int) {
    open()
    val local = call(argument)
    var x = 1
    val g = { x = 2 }
}
class Box<T>
class Limit";

fn keys<'db>(ctx: &InferenceContext<'db>) -> Keys<'db> {
    let lambda = at(ctx, "{ x = 2 }");
    Keys {
        solved: call_of(ctx, "open"),
        call: call_of(ctx, "call"),
        argument: argument(ctx, "call"),
        write: at(ctx, "x = 2"),
        lambda,
        scope: ctx.bwsm.scopes.scope_of(at(ctx, "x = 2")),
        binding: local(ctx.db, ctx.func, "local"),
        pat: pattern(ctx, "local"),
    }
}

struct Table {
    name: &'static str,
    record: for<'db> fn(&mut InferenceContext<'db>, Keys<'db>, Type<'db>),
    read: for<'db> fn(&'db dyn Db, &InferenceResult<'db>, Keys<'db>) -> Option<Type<'db>>,
}

/// Each table of a result that holds a type.
const TABLES: &[Table] = &[
    Table {
        name: "an expression",
        record: |ctx, keys, ty| {
            ctx.in_progress
                .record_expr(keys.argument, InferTy::Resolved(ty));
        },
        read: |_, result, keys| result.expr_types.get(keys.argument),
    },
    Table {
        name: "a local",
        record: |ctx, keys, ty| {
            ctx.binding_types
                .insert(keys.binding, InferTy::Resolved(ty));
        },
        read: |_, result, keys| result.binding_types.get(keys.binding).copied(),
    },
    Table {
        name: "an assigned value",
        record: |ctx, keys, ty| {
            ctx.record_assignment_value(keys.write, Some(InferTy::Resolved(ty)));
        },
        read: |_, result, keys| result.assignment_value_type(keys.write),
    },
    Table {
        name: "a value a closure writes",
        record: |ctx, keys, ty| {
            ctx.record_assignment_value(keys.write, Some(InferTy::Resolved(ty)));
        },
        read: |_, result, keys| match result.capture_value_types() {
            [(_, write, ty)] if *write == keys.write => Some(*ty),
            _ => None,
        },
    },
    Table {
        name: "a written type",
        record: |ctx, keys, ty| {
            let source = TypeRefSource::TypeCheck {
                expr: keys.argument,
            };
            ctx.in_progress.type_ref_resolutions.insert(source, ty);
        },
        read: |_, result, keys| {
            result.type_ref_resolution(&TypeRefSource::TypeCheck {
                expr: keys.argument,
            })
        },
    },
    Table {
        name: "a dispatch receiver",
        record: |ctx, keys, ty| {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(keys.call, ty);
        },
        read: |_, result, keys| result.dispatch_receiver_type(keys.call),
    },
    Table {
        name: "a type argument",
        record: |ctx, keys, ty| solve(ctx, keys.call, ty),
        read: |_, result, keys| match result.method_type_args(keys.call)?.args[..] {
            [only] => Some(only),
            _ => None,
        },
    },
    Table {
        name: "a record component",
        record: |ctx, keys, ty| {
            ctx.record_component_types.insert(keys.pat, ty);
        },
        read: |_, result, keys| result.record_component_type(keys.pat),
    },
    Table {
        name: "the supertype of an anonymous class",
        record: |ctx, _, ty| {
            ctx.in_progress.anonymous_supertypes.insert(3, ty);
        },
        read: |_, result, _| result.anonymous_supertype(3),
    },
    Table {
        name: "the parameter of a converted lambda",
        record: |ctx, keys, ty| {
            let limit = class_of(ctx, "Limit", &[]);
            ctx.in_progress
                .record_expr(keys.lambda, InferTy::Resolved(limit));
            let it = ImplicitIt {
                lambda: ParameterlessLambda::Own(keys.lambda),
                ty: Some(ty),
            };
            ctx.implicit_its.insert(keys.lambda, Some(it));
        },
        read: |db, result, keys| result.implicit_lambda_param(keys.lambda, db),
    },
    Table {
        name: "the receiver of a lambda",
        record: |ctx, keys, ty| {
            let receiver = LambdaReceiver {
                lambda: keys.lambda,
                ty,
            };
            ctx.lambda_receiver_scopes.insert(keys.scope, receiver);
        },
        read: |_, result, keys| result.lambda_receiver(keys.scope),
    },
];

/// A call gives its type argument at its end, which may be after the walk
/// recorded every type that names it.
#[test]
fn every_table_reads_a_variable_as_its_solution() {
    for table in TABLES {
        let (db, file) = kotlin(KOTLIN);
        let mut ctx = context(&*db, file, 0);
        let keys = keys(&ctx);
        solve(&mut ctx, keys.solved, int(&*db));
        let variable = open_variable(&ctx, keys.solved);
        let open = boxed(&ctx, TypeArg::Invariant(variable));
        (table.record)(&mut ctx, keys, open);
        let expected = boxed(&ctx, TypeArg::Invariant(int(&*db)));
        let result = finished(ctx);
        assert_eq!(
            (table.read)(&*db, &result, keys),
            Some(expected),
            "{}",
            table.name
        );
    }
}

/// Nothing outside the body can name a variable, so one that no call decided
/// leaves the error type behind.
#[test]
fn every_table_reads_an_open_variable_as_the_error_type() {
    for table in TABLES {
        let (db, file) = kotlin(KOTLIN);
        let mut ctx = context(&*db, file, 0);
        let keys = keys(&ctx);
        let variable = open_variable(&ctx, keys.solved);
        let open = boxed(&ctx, TypeArg::Invariant(variable));
        (table.record)(&mut ctx, keys, open);
        let error = Type::new_error(&*db);
        let expected = boxed(&ctx, TypeArg::Invariant(error));
        let result = finished(ctx);
        assert_eq!(
            (table.read)(&*db, &result, keys),
            Some(expected),
            "{}",
            table.name
        );
    }
}

/// The capture of a projected receiver lives as long as its invocation. What
/// Kotlin keeps of the result names the projection again.
#[test]
fn every_table_reads_the_capture_of_a_receiver_as_its_projection() {
    for table in TABLES {
        let (db, file) = kotlin(KOTLIN);
        let mut ctx = context(&*db, file, 0);
        let keys = keys(&ctx);
        let limit = class_of(&ctx, "Limit", &[]);
        let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), limit);
        let open = boxed(&ctx, TypeArg::Invariant(capture));
        (table.record)(&mut ctx, keys, open);
        let expected = boxed(&ctx, TypeArg::Covariant(limit));
        let result = finished(ctx);
        assert_eq!(
            (table.read)(&*db, &result, keys),
            Some(expected),
            "{}",
            table.name
        );
    }
}

/// A solution can hold a capture itself: it is put in before the captures are
/// read as their projections.
#[test]
fn a_capture_in_a_solution_is_read_as_its_projection() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let keys = keys(&ctx);
    let limit = class_of(&ctx, "Limit", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), limit);
    let variable = open_variable(&ctx, keys.solved);
    let id = ctx.pcla.variable(keys.solved, 0);
    let bound = vlie_inference_constraints::BoundSource::Receiver;
    let bound = vlie_inference_constraints::Bound::equal(limit, bound);
    assert!(ctx.pcla.record(&*db, id, bound, keys.solved));
    ctx.pcla.complete(&[(id, capture)]);
    ctx.binding_types
        .insert(keys.binding, InferTy::Resolved(variable));
    let result = finished(ctx);
    assert_eq!(result.binding_types.get(keys.binding), Some(&limit));
}

const JAVA: &str = "class Box<T> { void f(Box<?> x) { Object local = open(); } }";

/// A Java attribution captures at an expression, whose capture a result may
/// hold. One that belongs to an invocation has nothing to be read as: it is a
/// defect of the walk, which a debug build reports at the table.
#[test]
#[cfg_attr(
    debug_assertions,
    should_panic(expected = "a binding type holds solver state at the fixup boundary")
)]
fn a_java_result_holds_no_capture_of_an_invocation() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let binding = local(&*db, ctx.func, "local");
    let limit = class_of(&ctx, "Box", &[]);
    let capture = receiver_capture(&*db, class_id(&*db, file, "Box"), limit);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(capture));
    let result = finished(ctx);
    assert_eq!(
        result.binding_types.get(binding),
        Some(&Type::new_error(&*db))
    );
}

/// JLS 5.1.10 gives the capture at an expression to everything that reads the
/// expression, in its body or out of it.
#[test]
fn a_java_result_holds_the_capture_of_an_expression() {
    let (db, file) = java(JAVA);
    let mut ctx = context(&*db, file, 0);
    let call = call_of(&ctx, "open");
    let wildcard = boxed(&ctx, TypeArg::Star);
    ctx.in_progress
        .record_expr(call, InferTy::Resolved(wildcard));
    let InferTy::Resolved(captured) = ctx.expr_ty(call) else {
        panic!("a captured type");
    };
    assert_ne!(captured, wildcard);
    let binding = local(&*db, ctx.func, "local");
    ctx.binding_types
        .insert(binding, InferTy::Resolved(captured));
    let result = finished(ctx);
    assert_eq!(result.expr_types.get(call), Some(captured));
    assert_eq!(result.binding_types.get(binding), Some(&captured));
}

/// A number that nothing gave another type is an `Int` or a `Double`, or what
/// its suffix says.
#[test]
fn an_open_number_has_the_type_of_its_literal() {
    let (db, file) = kotlin(KOTLIN);
    for (open, primitive) in [
        (InferTy::IntLiteral, PrimitiveType::Int),
        (InferTy::LongLiteral, PrimitiveType::Long),
        (InferTy::FloatLiteral, PrimitiveType::Float),
        (InferTy::DoubleLiteral, PrimitiveType::Double),
    ] {
        let mut ctx = context(&*db, file, 0);
        let expected = Some(ctx.value_type(primitive));
        let keys = keys(&ctx);
        ctx.in_progress.record_expr(keys.argument, open.clone());
        ctx.binding_types.insert(keys.binding, open.clone());
        ctx.record_assignment_value(keys.write, Some(open.clone()));
        let result = finished(ctx);
        assert_eq!(result.expr_types.get(keys.argument), expected, "{open:?}");
        assert_eq!(
            result.binding_types.get(keys.binding).copied(),
            expected,
            "{open:?}"
        );
        assert_eq!(
            result.assignment_value_type(keys.write),
            expected,
            "{open:?}"
        );
    }
}

/// What unification found last stands for a variable of the table, wherever
/// it was recorded first.
#[test]
fn an_unknown_of_the_table_has_what_unification_found() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let keys = keys(&ctx);
    let (found, lost) = (ctx.table.fresh_var(), ctx.table.fresh_var());
    ctx.in_progress.record_expr(keys.argument, found.clone());
    ctx.binding_types.insert(keys.binding, found.clone());
    ctx.in_progress.record_expr(keys.call, lost);
    assert!(ctx.table.unify(&*db, found, InferTy::Resolved(int(&*db))));
    let result = finished(ctx);
    assert_eq!(result.expr_types.get(keys.argument), Some(int(&*db)));
    assert_eq!(result.binding_types.get(keys.binding), Some(&int(&*db)));
    assert_eq!(
        result.expr_types.get(keys.call),
        Some(Type::new_error(&*db))
    );
}

/// The walk leaves no record for code it doesn't reach, and the result says
/// so rather than name a type.
#[test]
fn an_expression_the_walk_never_reached_has_no_type() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let keys = keys(&ctx);
    ctx.in_progress
        .record_expr(keys.argument, InferTy::Resolved(int(&*db)));
    let result = finished(ctx);
    let typed: Vec<_> = result.expr_types.iter().collect();
    assert_eq!(typed, [(keys.argument, int(&*db))]);
}

/// A variable keeps what its occurrence says of `null`.
#[test]
fn a_nullable_occurrence_makes_its_solution_nullable() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let keys = keys(&ctx);
    solve(&mut ctx, keys.solved, int(&*db));
    let nullable = open_variable(&ctx, keys.solved);
    let nullable = nullable.with_top_nullability(&*db, Nullability::Nullable);
    ctx.binding_types
        .insert(keys.binding, InferTy::Resolved(nullable));
    let result = finished(ctx);
    let expected = int(&*db).with_top_nullability(&*db, Nullability::Nullable);
    assert_eq!(result.binding_types.get(keys.binding), Some(&expected));
}

/// `T & Any` is `T` without `null`. With `T` known there is nothing left to
/// intersect, and `Nothing?` without `null` is `Nothing`.
#[test]
fn a_definitely_non_null_occurrence_is_its_solution_without_null() {
    let (db, file) = kotlin(KOTLIN);
    let any = TypeId::new(
        &*db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["Any"]),
    );
    let any = TypeKind::Applied {
        base: any,
        args: Box::new([]),
        outer: None,
    };
    let any = Type::new(&*db, any, Nullability::NotNull);
    let nullable = int(&*db).with_top_nullability(&*db, Nullability::Nullable);
    for (solution, expected) in [
        (Some(nullable), int(&*db)),
        (
            Some(Type::new_never(&*db, Nullability::Nullable)),
            Type::new_never(&*db, Nullability::NotNull),
        ),
        (None, Type::new_error(&*db)),
    ] {
        let mut ctx = context(&*db, file, 0);
        let keys = keys(&ctx);
        if let Some(solution) = solution {
            solve(&mut ctx, keys.solved, solution);
        }
        let parts = Box::new([open_variable(&ctx, keys.solved), any]);
        let ty = Type::new(&*db, TypeKind::Intersection(parts), Nullability::NotNull);
        ctx.binding_types
            .insert(keys.binding, InferTy::Resolved(ty));
        let result = finished(ctx);
        assert_eq!(
            result.binding_types.get(keys.binding),
            Some(&expected),
            "{solution:?}"
        );
    }
}

/// The kinds of source stand in a fixed order, and each kind in the order of
/// its expressions or patterns, whatever order the walk found them in.
#[test]
fn a_written_type_is_found_by_its_source() {
    let (db, file) = kotlin(KOTLIN);
    let mut ctx = context(&*db, file, 0);
    let keys = keys(&ctx);
    let limit = class_of(&ctx, "Limit", &[]);
    let sources = [
        (
            TypeRefSource::ConstructorReference { expr: keys.call },
            limit,
        ),
        (TypeRefSource::SuperQualifier { expr: keys.call }, int(&*db)),
        (
            TypeRefSource::Pattern { pat: keys.pat },
            boxed(&ctx, TypeArg::Star),
        ),
        (TypeRefSource::TypeCheck { expr: keys.call }, limit),
        (
            TypeRefSource::TypeCheck {
                expr: keys.argument,
            },
            int(&*db),
        ),
        (
            TypeRefSource::TypeCheck { expr: keys.solved },
            boxed(&ctx, TypeArg::Star),
        ),
    ];
    for (source, ty) in sources {
        ctx.in_progress.type_ref_resolutions.insert(source, ty);
    }
    let result = finished(ctx);
    for (source, ty) in sources {
        assert_eq!(result.type_ref_resolution(&source), Some(ty), "{source:?}");
    }
    let absent = TypeRefSource::SuperQualifier {
        expr: keys.argument,
    };
    assert_eq!(result.type_ref_resolution(&absent), None);
}
