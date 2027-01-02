// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Computes the common inferred type of two attributed branch values.

use vlie_type_model::{InferTy, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::is_java;
use vlie_inference_context::utils::is_never;
use vlie_inference_context::utils::unboxed_primitive_infer;
use vlie_inference_receiver_lookup::operand_types::same_wrapper_class;
use vlie_inference_type_attribution::operand_attribution::box_for_java_reference_lub;

/// Least upper bound of two `InferTy` values.
pub fn lub_infer<'db>(
    ctx: &mut InferenceContext<'db>,
    a: InferTy<'db>,
    b: InferTy<'db>,
) -> InferTy<'db> {
    // If both are the same, trivial.
    if a == b {
        return a;
    }
    // Two operands of one wrapper class keep that wrapper type.
    if is_java(ctx)
        && let Some(wrapper) = same_wrapper_class(ctx, &a, &b)
    {
        return wrapper;
    }
    // JLS §15.25 classifies a conditional or switch expression from its
    // operand types before any target type: when both operands are convertible
    // to a primitive of the same family (including numeric literals), it is a
    // boolean (Table 15.25-A) or numeric (Table 15.25-B) form.
    if is_java(ctx)
        && let (Some(pa), Some(pb)) = (
            unboxed_primitive_infer(ctx.db, &a),
            unboxed_primitive_infer(ctx.db, &b),
        )
        && matches!(pa, PrimitiveType::Boolean) == matches!(pb, PrimitiveType::Boolean)
    {
        return if matches!(pa, PrimitiveType::Boolean) {
            InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean))
        } else if let Some(promoted) =
            vlie_type_relations::subtype_checker::primitives::common_primitive_widening(pa, pb)
        {
            InferTy::Resolved(ctx.value_type(promoted))
        } else {
            // Every pair of numeric primitives has a promoted type.
            let promoted =
                vlie_type_model::constant::binary_promotion(pa, pb).expect("numeric operands");
            InferTy::Resolved(ctx.value_type(promoted))
        };
    }
    // When null and a diverging arm meet, null is the only possible value.
    if is_never(ctx, &a) {
        return b;
    }
    if is_never(ctx, &b) {
        return a;
    }
    match (&a, &b) {
        // If one is Never, the other wins — in Java, JLS §15.25.3 boxes a
        // primitive other branch (`cond ? longVal : null` has type
        // `java.lang.Long`, not `long`); in Kotlin, a nullable bottom
        // (`null` / `Nothing?`) preserves nullability on the result.
        (InferTy::Resolved(ta), _) if matches!(ta.kind(ctx.db), TypeKind::Never) => {
            if is_java(ctx) {
                if let Some(boxed) = box_for_java_reference_lub(ctx.db, ctx.view, &b) {
                    return InferTy::Resolved(boxed);
                }
            } else if let Some(tb) =
                vlie_inference_expression_disambiguation::integer_literal::operand_type(ctx, &b)
                && !matches!(tb.kind(ctx.db), TypeKind::Error)
            {
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                return InferTy::Resolved(checker.common_supertype(*ta, tb));
            }
            return b;
        }
        (_, InferTy::Resolved(tb)) if matches!(tb.kind(ctx.db), TypeKind::Never) => {
            if is_java(ctx) {
                if let Some(boxed) = box_for_java_reference_lub(ctx.db, ctx.view, &a) {
                    return InferTy::Resolved(boxed);
                }
            } else if let Some(ta) =
                vlie_inference_expression_disambiguation::integer_literal::operand_type(ctx, &a)
                && !matches!(ta.kind(ctx.db), TypeKind::Error)
            {
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                return InferTy::Resolved(checker.common_supertype(ta, *tb));
            }
            return a;
        }
        // Unify variables.
        (InferTy::Var(_), _) => {
            ctx.table.unify(ctx.db, a.clone(), b.clone());
            return a;
        }
        (_, InferTy::Var(_)) => {
            ctx.table.unify(ctx.db, a.clone(), b.clone());
            return b;
        }
        _ => {}
    }
    let resolved_pair = if is_java(ctx) {
        box_for_java_reference_lub(ctx.db, ctx.view, &a)
            .zip(box_for_java_reference_lub(ctx.db, ctx.view, &b))
    } else {
        // An untyped Kotlin constant takes the integer type beside it, and
        // is an `Int` beside any other: `if (b) 1 else 2L` is a `Long`.
        vlie_inference_expression_disambiguation::integer_literal::operand_type(ctx, &a)
            .zip(vlie_inference_expression_disambiguation::integer_literal::operand_type(ctx, &b))
    };
    if let Some((ta, tb)) = resolved_pair {
        if !is_java(ctx) {
            return InferTy::Resolved(crate::branch_type_facts::join(ctx, ta, tb));
        }
        // An unresolved branch makes the joined expression's type `Error`
        // symmetrically so overload selection and downstream checks do not
        // invent a concrete type from the surviving branch alone.
        if matches!(ta.kind(ctx.db), TypeKind::Error) || matches!(tb.kind(ctx.db), TypeKind::Error)
        {
            return InferTy::Resolved(Type::new_error(ctx.db));
        }
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
        return InferTy::Resolved(checker.common_supertype(ta, tb));
    }
    a
}
