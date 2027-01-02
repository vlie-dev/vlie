// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binds implicit callback parameters as attribution enters their lambda.

use vlie_hir_queries::{ExprId, ImplicitParam, ParameterlessLambda};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_overload_applicability::functional_descriptors::{
    Descriptor, target_descriptor,
};

use vlie_inference_receiver_lookup::implicit_parameter_types::MAX_NO_TARGET_DEPTH;
use vlie_inference_receiver_lookup::implicit_parameter_types::of;
use vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param;
use vlie_inference_type_attribution::implicit_parameter_inference::inside;
use vlie_inference_type_attribution::implicit_parameter_inference::is_open_result;
/// The implicit parameter that `it` names somewhere.
use vlie_inference_type_lookup::implicit_parameter_context::asks_nothing;

/// Record what `it` names in the Kotlin lambda `lambda`, which the walk has
/// reached with its target in `ctx`, and return the lambda's own implicit
/// parameter. `taken` is the parameter list of the target, a function type
/// without its receiver or a functional interface's method, when it is known
/// to be either. `None` for a lambda that has a parameter list, an anonymous
/// `fun` and a Java lambda, which have no implicit parameter.
pub(crate) fn enter<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    taken: Option<&[Type<'db>]>,
) -> Option<Type<'db>> {
    if vlie_inference_context::utils::is_java(ctx) || !takes_implicit_param(ctx, lambda) {
        return None;
    }
    let own = match taken {
        Some(&[only]) => ImplicitParam::Typed(only),
        Some(_) => ImplicitParam::Absent,
        None if gives_no_target(ctx) => ImplicitParam::Absent,
        None => ImplicitParam::Unknown,
    };
    // The lambdas around this one are typed first, so theirs is known and
    // no use of `it` has to follow the chain of lambdas again.
    let it = match own {
        ImplicitParam::Absent => ctx
            .kotlin_sites()
            .parameterless_lambda_around(lambda)
            .and_then(|around| inside(ctx, around)),
        _ => of(ParameterlessLambda::Own(lambda), own),
    };
    ctx.implicit_its.insert(lambda, it);
    match own {
        ImplicitParam::Typed(ty) => Some(ty),
        ImplicitParam::Absent | ImplicitParam::Unknown => None,
    }
}

/// Whether the context the walk stands in gives an expression no target at
/// all, or one that makes no function of a lambda. False where inference
/// doesn't know the target, about which nothing may be concluded.
pub fn gives_no_target(ctx: &InferenceContext<'_>) -> bool {
    match ctx.expected() {
        Expected::Type(InferTy::Resolved(ty)) => is_no_target(ctx, *ty),
        _ => asks_nothing(ctx),
    }
}

/// Whether a lambda written against `ty` is a function of no known type:
/// `ty` is neither a function type nor an interface Kotlin converts a lambda
/// to, such as `Any` or a plain interface. False for a type that can't be
/// read far enough to tell.
pub fn is_no_target<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    is_no_target_bounded(ctx, ty, 0)
}

/// Is no target bounded.
fn is_no_target_bounded<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, depth: usize) -> bool {
    if depth >= MAX_NO_TARGET_DEPTH {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::Primitive(_) | TypeKind::Array(_) | TypeKind::Unit => true,
        TypeKind::Flexible { lower, .. } => is_no_target_bounded(ctx, *lower, depth + 1),
        TypeKind::Applied { .. } => {
            matches!(target_descriptor(ty, ctx), Descriptor::NotFunctional(_))
        }
        TypeKind::Intersection(parts) => {
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|&part| is_no_target_bounded(ctx, part, depth + 1))
        }
        TypeKind::TypeParam { owner, index } => {
            let Some(written) = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                ctx.db, ctx.view, *owner, *index,
            ) else {
                return false;
            };
            if written.is_empty() {
                // An unbounded Kotlin type parameter has implicit bound `Any?`,
                // which rules out a functional target.
                return true;
            }
            !written.iter().any(|bound| bound.has_error(ctx.db))
                && written
                    .into_iter()
                    .all(|bound| is_no_target_bounded(ctx, bound, depth + 1))
        }
        TypeKind::InferVar { .. } => is_open_result(ctx, ty),
        _ => false,
    }
}
