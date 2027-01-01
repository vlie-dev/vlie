// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The common supertype of the values a Kotlin branching expression can have
//! (SPC-0560).
//!
//! kotlinc infers a branching expression as one call that takes every branch,
//! so what one branch leaves open another one decides, whichever comes first:
//! `Pair(emptyList(), names)` beside `Pair(counts, emptyList())` is a
//! `Pair<List<Int>, List<String>>`. A branch whose type is an error has a
//! report of its own and constrains nothing (`ErrorTypeInArguments`), so the
//! others alone give the type: `if (b) missing else 1` is an `Int`.

use vlie_type_model::{InferTy, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

/// The type of an expression whose value has one of `types`, an error when
/// all of them are.
///
/// It is one also where the known types are only those of null or of no
/// value. kotlinc has a `Nothing?` there, but an error here can also be a
/// valid value whose type wasn't inferred, and that isn't always null.
pub fn of_types<'db>(
    ctx: &mut InferenceContext<'db>,
    types: impl IntoIterator<Item = InferTy<'db>>,
) -> InferTy<'db> {
    let mut joined: Option<InferTy<'db>> = None;
    let mut has_unknown = false;
    for ty in types {
        let ty = ctx.table.shallow_resolve(ty);
        if is_unknown(ctx, &ty) {
            has_unknown = true;
            continue;
        }
        let Some(before) = joined.take() else {
            joined = Some(ty);
            continue;
        };
        let both = crate::branch_type_join::lub_infer(ctx, before, ty);
        let both = ctx.table.shallow_resolve(both);
        // Two known types with none in common leave nothing for a third one
        // to decide.
        if is_unknown(ctx, &both) {
            return both;
        }
        joined = Some(both);
    }
    joined
        .filter(|ty| !has_unknown || !is_nothing(ctx, ty))
        .unwrap_or_else(|| InferTy::Resolved(Type::new_error(ctx.db)))
}

/// Whether `ty` is that of null or of no value.
pub fn is_nothing<'db>(ctx: &mut InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ctx.table.shallow_resolve(ty.clone()), InferTy::Resolved(ty) if matches!(ty.kind(ctx.db), TypeKind::Never)
        || vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, ty).is_nothing(ctx.db))
}

/// Whether the type has no resolved information for a branch join.
pub fn is_unknown<'db>(ctx: &mut InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ctx.table.shallow_resolve(ty.clone()), InferTy::Resolved(ty) if matches!(ty.kind(ctx.db), TypeKind::Error))
}

/// The type of an expression whose value is an `a` or a `b`.
///
/// The type arguments each leaves open are first taken from the other. One
/// that both leave open fits any other and says nothing beside it, and
/// neither does an error, whichever comes first.
pub fn join<'db>(ctx: &InferenceContext<'db>, a: Type<'db>, b: Type<'db>) -> Type<'db> {
    if matches!(a.kind(ctx.db), TypeKind::Error) {
        return b;
    }
    if matches!(b.kind(ctx.db), TypeKind::Error) {
        return a;
    }
    let (a, b) = (complete(ctx, a, b), complete(ctx, b, a));
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    if a.has_error(ctx.db) || b.has_error(ctx.db) {
        if !b.has_error(ctx.db) && checker.is_subtype(a, b) {
            return b;
        }
        if checker.is_subtype(b, a) {
            return a;
        }
        if checker.is_subtype(a, b) {
            return b;
        }
    }
    // A lambda among the branches takes its shape from the expected type or
    // the other branches, which its own type here, with parameters or a result
    // not known, doesn't show. Known function types have a common supertype.
    if matches!(a.kind(ctx.db), TypeKind::Function { .. })
        && matches!(b.kind(ctx.db), TypeKind::Function { .. })
        && (a.has_error(ctx.db) || b.has_error(ctx.db))
    {
        return Type::new_error(ctx.db);
    }
    checker.common_supertype(a, b)
}

/// `ty` with each type argument it leaves open taken from `other`, read as a
/// value of the same class. An argument `ty` knows stays as it is, and so
/// does an open one that `other` doesn't have or leaves open as well.
pub fn complete<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, other: Type<'db>) -> Type<'db> {
    let db = ctx.db;
    if !ty.has_error(db) {
        return ty;
    }
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return ty;
    };
    let of_class = |ty: &Type<'db>| matches!(ty.kind(db), TypeKind::Applied { base: class, .. } if class == base);
    let known = if of_class(&other) {
        Some(other)
    } else {
        vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, other)
            .iter()
            .copied()
            .find(of_class)
    };
    let Some(TypeKind::Applied {
        args: known,
        outer: known_outer,
        ..
    }) = known.map(|known| known.kind(db))
    else {
        return ty;
    };
    if known.len() != args.len() {
        return ty;
    }
    let args = args
        .iter()
        .zip(known.iter())
        .map(|(arg, known)| complete_argument(ctx, arg, known))
        .collect();
    let outer = match (*outer, *known_outer) {
        (Some(outer), Some(known_outer)) => Some(complete(ctx, outer, known_outer)),
        (outer, _) => outer,
    };
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args,
            outer,
        },
        ty.nullability(db),
    )
}

/// The type argument `arg` with what it leaves open taken from `known`, the
/// argument of the same parameter in another branch. An open argument is
/// `known` with its projection and its nullability.
fn complete_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: &TypeArg<'db>,
    known: &TypeArg<'db>,
) -> TypeArg<'db> {
    let filled = |ty: Type<'db>| match known.inner() {
        Some(known) if matches!(ty.kind(ctx.db), TypeKind::Error) => known,
        Some(known) => complete(ctx, ty, known),
        None => ty,
    };
    match *arg {
        TypeArg::Invariant(ty) if matches!(ty.kind(ctx.db), TypeKind::Error) => known.clone(),
        TypeArg::Invariant(ty) => TypeArg::Invariant(filled(ty)),
        TypeArg::Covariant(ty) => TypeArg::Covariant(filled(ty)),
        TypeArg::Contravariant(ty) => TypeArg::Contravariant(filled(ty)),
        TypeArg::Star => TypeArg::Star,
    }
}
