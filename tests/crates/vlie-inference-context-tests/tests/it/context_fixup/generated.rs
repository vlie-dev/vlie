// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Properties of the published result over many generated types and orders.

use vlie_hir_queries::{DefKind, ExprId, InferenceResult, InnerClass, NarrowTarget, Narrowing};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{boolean, box_class, boxed, int, kotlin, local, solve};
use crate::support::{call_of, class_of, context, finished, open_variable, receiver_capture};

const SOURCE: &str = "fun f(p: Any?) { a(1); b(2); c(3, 4); d(e(5), g(6, h(p))) }
class Box<T>
class Limit";

/// A sequence of small numbers that depends on the seed alone.
struct Choices(u64);

impl Choices {
    fn next(&mut self, below: u64) -> u64 {
        // The multiplier and increment of Knuth's MMIX generator, whose high
        // bits are the well mixed ones.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

/// A type of the shape that `choices` gives, with `leaves` where it ends. Two
/// calls with equal choices differ in their leaves alone.
fn shaped<'db>(
    ctx: &InferenceContext<'db>,
    choices: &mut Choices,
    depth: u32,
    leaves: [Type<'db>; 3],
) -> Type<'db> {
    let db = ctx.db;
    let shape = if depth == 0 { 0 } else { choices.next(6) };
    if shape == 0 {
        let leaf = leaves[usize::try_from(choices.next(3)).expect("a small number")];
        return leaf;
    }
    let part = |choices: &mut Choices| shaped(ctx, choices, depth - 1, leaves);
    let kind = match shape {
        1 | 2 => {
            let argument = part(choices);
            let argument = match choices.next(3) {
                0 => TypeArg::Invariant(argument),
                1 => TypeArg::Covariant(argument),
                _ => TypeArg::Contravariant(argument),
            };
            return boxed(ctx, argument);
        }
        3 => TypeKind::Array(part(choices)),
        4 => TypeKind::Applied {
            base: box_class(ctx),
            args: Box::new([TypeArg::Invariant(part(choices)), TypeArg::Star]),
            outer: Some(boxed(ctx, TypeArg::Invariant(part(choices)))),
        },
        _ => {
            let receiver = (choices.next(2) == 0).then(|| part(choices));
            let params = (0..choices.next(3)).map(|_| part(choices)).collect();
            TypeKind::Function {
                receiver,
                params,
                ret: part(choices),
                suspend: choices.next(2) == 0,
            }
        }
    };
    let nullable = choices.next(2) == 0;
    Type::new(
        db,
        kind,
        if nullable {
            Nullability::Nullable
        } else {
            Nullability::NotNull
        },
    )
}

/// Publishing a type changes its variables and nothing else, at any depth and
/// in any position.
#[test]
fn a_published_type_differs_in_its_variables_alone() {
    let (db, file) = kotlin(SOURCE);
    let mut open_types = 0;
    for seed in 0..400 {
        let mut ctx = context(&*db, file, 0);
        let (solved, lost) = (call_of(&ctx, "a"), call_of(&ctx, "b"));
        solve(&mut ctx, solved, int(&*db));
        let limit = class_of(&ctx, "Limit", &[]);
        let open = [
            open_variable(&ctx, solved),
            open_variable(&ctx, lost),
            limit,
        ];
        let closed = [int(&*db), Type::new_error(&*db), limit];
        let recorded = shaped(&ctx, &mut Choices(seed), 4, open);
        let expected = shaped(&ctx, &mut Choices(seed), 4, closed);
        open_types += usize::from(recorded.has_solver_state(&*db));
        let binding = local(&*db, ctx.func, "p");
        ctx.binding_types
            .insert(binding, InferTy::Resolved(recorded));
        let result = finished(ctx);
        assert_eq!(
            result.binding_types.get(binding),
            Some(&expected),
            "seed {seed}"
        );
    }
    assert!(open_types > 200, "{open_types} types with a variable");
}

/// Wherever a type holds the capture of an invocation, what is published
/// holds none.
#[test]
fn a_published_type_holds_no_capture_of_an_invocation() {
    let (db, file) = kotlin(SOURCE);
    for seed in 0..400 {
        let mut ctx = context(&*db, file, 0);
        let solved = call_of(&ctx, "a");
        let limit = class_of(&ctx, "Limit", &[]);
        let capture = receiver_capture(&*db, box_class(&ctx), limit);
        solve(&mut ctx, solved, boolean(&*db));
        let leaves = [capture, open_variable(&ctx, solved), limit];
        let recorded = shaped(&ctx, &mut Choices(seed), 4, leaves);
        let binding = local(&*db, ctx.func, "p");
        ctx.binding_types
            .insert(binding, InferTy::Resolved(recorded));
        let result = finished(ctx);
        let published = *result.binding_types.get(binding).expect("the type");
        assert!(
            !published.has_solver_state(&*db),
            "seed {seed}: {published:?}"
        );
        assert!(!published.has_error(&*db), "seed {seed}: {published:?}");
    }
}

/// Fill the tables of the walk for each of `exprs` in turn, with entries that
/// depend on the expression alone.
fn walked<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    order: impl Fn(&mut Vec<ExprId<'db>>),
) -> InferenceResult<'db> {
    let mut ctx = context(db, file, 0);
    let mut exprs: Vec<_> = ctx.bwsm.body.exprs.iter().map(|(id, _)| id).collect();
    order(&mut exprs);
    let (class, binding) = (box_class(&ctx), local(db, ctx.func, "p"));
    for expr in exprs {
        let index = expr.into_raw().into_u32();
        let ty = (0..index % 3).fold(int(db), |ty, _| boxed(&ctx, TypeArg::Invariant(ty)));
        ctx.in_progress.record_expr(expr, InferTy::Resolved(ty));
        ctx.in_progress.dispatch_receiver_types.insert(expr, ty);
        ctx.in_progress
            .type_names
            .insert(expr, vlie_hir_queries::TypeName::Type(class));
        ctx.in_progress
            .constructor_resolutions
            .insert(expr, (class, index));
        ctx.operator_resolutions.insert(expr, (class, index));
        ctx.invoked_operators.insert(expr, (class, index + 1));
        ctx.smart_casts.insert(expr);
        ctx.ruled_out
            .insert(expr, Box::new([Narrowing::IsNotType(ty)]));
        let class = if index.is_multiple_of(2) {
            InnerClass::Anonymous(index)
        } else {
            InnerClass::Local(index)
        };
        let fact = (NarrowTarget::Local(binding), Narrowing::IsType(ty));
        ctx.class_facts.insert(class, Box::new([fact]));
    }
    finished(ctx)
}

/// A result is compared with that of the run before, so nothing of the order
/// in which a walk filled its tables may show in it.
#[test]
fn a_result_does_not_depend_on_the_order_of_the_walk() {
    let (db, file) = kotlin(SOURCE);
    let forward = walked(&*db, file, |_| {});
    let last = forward.expr_types.iter().count();
    assert!(last > 12, "{last} expressions");
    assert!(forward == walked(&*db, file, |exprs| exprs.reverse()));
    for step in 1..last {
        assert!(
            forward == walked(&*db, file, |exprs| exprs.rotate_left(step)),
            "from {step}"
        );
    }
    let constructors = forward.constructor_resolutions();
    assert!(constructors.is_sorted_by_key(|(expr, _)| expr.into_raw()));
    let of_expression = |definition: DefKind<'_>| match definition {
        DefKind::Function(member) | DefKind::Constructor(member) => member.index,
        _ => panic!("a member that can be called"),
    };
    for (expr, constructor) in constructors {
        assert_eq!(of_expression(constructor.kind), expr.into_raw().into_u32());
    }
}
