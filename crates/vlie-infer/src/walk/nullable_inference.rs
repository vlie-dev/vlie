// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's choice between `T` and `T & Any` for a type argument.
//!
//! An argument of the type `T` passed for a parameter of the type `A?` says
//! only that `A` holds `T & Any`. kotlinc infers that type where the result
//! can widen it, `List<T & Any>`, and `T` itself where the result is
//! invariant or contravariant in `A`, `MutableList<T>`.

use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::kotlin_view::{definitely_non_null, holds_null};

use super::candidate::OwnTypeParams;

/// Replace each `T & Any` of `solved`, what the call gives the type
/// parameters `own`, by `T` where the call's result `result` needs the exact
/// type. `given` is what the arguments and the target are: one that is a
/// `T & Any` itself keeps it.
pub(super) fn widen_to_type_variables<'db>(
    ctx: &InferenceContext<'db>,
    own: &OwnTypeParams<'db>,
    result: Type<'db>,
    given: &[Type<'db>],
    solved: &mut [Type<'db>],
) {
    for (index, solution) in solved.iter_mut().enumerate() {
        let TypeKind::Intersection(parts) = solution.kind(ctx.db) else {
            continue;
        };
        let Some(&variable) = parts
            .iter()
            .find(|part| holds_null(ctx.db, ctx.view, **part))
        else {
            continue;
        };
        let takes_null = own.bounds.get(index).is_some_and(|bounds| {
            bounds.iter().all(|bound| {
                bound.nullability(ctx.db) == Nullability::Nullable
                    || holds_null(ctx.db, ctx.view, *bound)
            })
        });
        if takes_null
            && *solution == definitely_non_null(ctx.db, ctx.view, variable)
            && !given.iter().any(|ty| mentions(ctx, *ty, *solution))
            && needs_exact(ctx, result, own.owner, index as u16)
        {
            *solution = variable;
        }
    }
}

/// Whether `part` is `ty` or a type argument in it.
fn mentions<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, part: Type<'db>) -> bool {
    ty == part
        || match ty.kind(ctx.db) {
            TypeKind::Applied { args, .. } => args
                .iter()
                .filter_map(TypeArg::inner)
                .any(|arg| mentions(ctx, arg, part)),
            TypeKind::Array(element) => mentions(ctx, *element, part),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => receiver
                .iter()
                .chain(params)
                .chain([ret])
                .any(|ty| mentions(ctx, *ty, part)),
            _ => false,
        }
}

/// Whether `ty` has the type parameter `index` of `owner` in a position that
/// can't widen it.
fn needs_exact<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    let named = |ty: Type<'db>| ty.mentions_type_param(ctx.db, owner, index);
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } => {
            let declared = vlie_hir::class_type_params(ctx.db, ctx.view, *base);
            args.iter().enumerate().any(|(position, arg)| {
                let widens = match arg {
                    TypeArg::Covariant(_) => true,
                    TypeArg::Invariant(_) => declared
                        .get(position)
                        .is_some_and(|p| p.variance == vlie_def::Variance::Covariant),
                    _ => false,
                };
                arg.inner().is_some_and(|inner| {
                    if widens {
                        needs_exact(ctx, inner, owner, index)
                    } else {
                        named(inner)
                    }
                })
            })
        }
        TypeKind::Array(element) => named(*element),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.iter().chain(params).any(|ty| named(*ty))
                || needs_exact(ctx, *ret, owner, index)
        }
        _ => false,
    }
}
