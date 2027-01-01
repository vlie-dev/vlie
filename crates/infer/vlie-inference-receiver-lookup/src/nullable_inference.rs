// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's choice between `T` and `T & Any` for a type argument.
//!
//! An argument of the type `T` passed for a parameter of the type `A?` says
//! only that `A` holds `T & Any`. kotlinc infers that type where the result
//! can widen it, `List<T & Any>`, and `T` itself where the result is
//! invariant or contravariant in `A`, `MutableList<T>`.

use rustc_hash::FxHashSet;
use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_hierarchy::kotlin_nullability::{definitely_non_null, holds_null};

use vlie_inference_context::state::OwnTypeParams;

/// Maximum number of distinct type nodes inspected by [`mentions`] or
/// [`needs_exact`] before returning `None` (unknown) so pathologically deep
/// or cyclic type graphs stay bounded without claiming a definite `false`.
const MAX_TYPE_VISIT_NODES: usize = 512;

/// Replace each `T & Any` of `solved`, what the call gives the type
/// parameters `own`, by `T` where the call's result `result` needs the exact
/// type. `given` is what the arguments and the target are: one that is a
/// `T & Any` itself keeps it.
pub fn widen_to_type_variables<'db>(
    ctx: &InferenceContext<'db>,
    own: &OwnTypeParams<'db>,
    result: Type<'db>,
    given: &[Type<'db>],
    solved: &mut [Type<'db>],
) {
    for (index, solution) in solved.iter_mut().enumerate() {
        let Ok(param_index) = u16::try_from(index) else {
            continue;
        };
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
            && !given
                .iter()
                .any(|ty| mentions(ctx, *ty, *solution).unwrap_or(true))
            && needs_exact(ctx, result, own.owner, param_index).unwrap_or(false)
        {
            *solution = variable;
        }
    }
}

/// Whether `part` is `ty` or appears inside it, or `None` when the traversal
/// reaches `MAX_TYPE_VISIT_NODES` so callers can take the conservative path.
pub fn mentions<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, part: Type<'db>) -> Option<bool> {
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    let mut visited = 0usize;
    while let Some(cur) = work.pop() {
        if cur == part {
            return Some(true);
        }
        if !seen.insert(cur) {
            continue;
        }
        visited += 1;
        if visited > MAX_TYPE_VISIT_NODES {
            return None;
        }
        match cur.kind(ctx.db) {
            TypeKind::Applied { args, outer, .. } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                work.extend(args.iter().filter_map(TypeArg::inner));
            }
            TypeKind::Array(element) => work.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    work.push(*r);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    Some(false)
}

/// Whether `ty` has the type parameter `index` of `owner` in a position that
/// can't widen it, or `None` when the traversal reaches `MAX_TYPE_VISIT_NODES`
/// so callers can take the conservative path.
pub fn needs_exact<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<bool> {
    if !ty.has_type_param(ctx.db) {
        return Some(false);
    }
    let named = |ty: Type<'db>| ty.mentions_type_param(ctx.db, owner, index);
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    let mut visited = 0usize;
    while let Some(cur) = work.pop() {
        if !cur.has_type_param(ctx.db) || !seen.insert(cur) {
            continue;
        }
        visited += 1;
        if visited > MAX_TYPE_VISIT_NODES {
            return None;
        }
        match cur.kind(ctx.db) {
            TypeKind::Applied { base, args, outer } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                let declared = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base);
                for (position, arg) in args.iter().enumerate() {
                    let widens = match arg {
                        TypeArg::Covariant(_) => true,
                        TypeArg::Invariant(_) => declared
                            .get(position)
                            .is_some_and(|p| p.variance == vlie_item_tree::Variance::Covariant),
                        _ => false,
                    };
                    if let Some(inner) = arg.inner() {
                        if widens {
                            work.push(inner);
                        } else if named(inner) {
                            return Some(true);
                        }
                    }
                }
            }
            TypeKind::Array(element) => {
                if named(*element) {
                    return Some(true);
                }
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if receiver.iter().chain(params).any(|ty| named(*ty)) {
                    return Some(true);
                }
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            _ => {}
        }
    }
    Some(false)
}
