// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type K2's `ResultTypeResolver` gives a variable from its bounds.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_hierarchy::declared_bounds::declared_bounds_as_written;
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{CaptureBounds, CaptureSite, Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::glb;

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::constraints::{preferring_proper, resolve_lower_lub};
use vlie_inference_constraints::{
    Constraint, InferVar, InferenceSession, Rel, Resolution, StepSet, contains_unresolved_type,
};

use crate::ground::{kotlin_nullable, reduce_ground_kotlin};
use crate::only_input::satisfies_only_input_types;
use crate::readiness::{contains_integer_literal, is_nothing_type};

/// Kotlin resolution steps: equality (preferring non-ILT equalities), then the
/// lower-bound `lub` (preserving `Nothing?` nullability) or the upper-bound
/// intersection, as [`resolved_from_upper_bounds`] says.
pub(crate) fn resolve<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    if let Some(equality) = resolve_equality(db, sess, var) {
        return Resolution::Solved(equality);
    }
    if steps < StepSet::EqLower {
        return Resolution::NoBound;
    }
    let resolved = if !resolved_from_upper_bounds(db, sess, var) {
        let lowers = preferring_proper(db, sess, &var.bounds.lower);
        resolve_lowers(db, sess, var, &lowers)
    } else if steps < StepSet::All {
        return Resolution::NoBound;
    } else if let Some(capture) = recursive_declared_capture(db, sess, var) {
        return Resolution::Solved(capture);
    } else {
        let uppers = preferring_proper(db, sess, &var.bounds.upper);
        if uppers.is_empty() {
            return Resolution::NoBound;
        }
        glb::resolve_upper_glb(db, sess.view, &uppers)
    };
    if matches!(resolved.kind(db), TypeKind::Error)
        || !satisfies_only_input_types(db, sess, var, resolved)
    {
        return Resolution::Failed;
    }
    Resolution::Solved(resolved)
}

/// The type an equality bound gives `var`: the first that is neither an
/// integer literal nor flexible, or else the first that isn't flexible, or
/// else the upper end of the first one.
fn resolve_equality<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    preferring_proper(db, sess, &var.bounds.equal)
        .into_iter()
        .min_by_key(|ty| match ty.kind(db) {
            TypeKind::Flexible { .. } => 2,
            TypeKind::IntegerLiteral(_) => 1,
            _ => 0,
        })
        .map(|ty| match ty.kind(db) {
            TypeKind::Flexible { upper, .. } => *upper,
            _ => ty,
        })
}

/// Whether the upper bounds of `var` decide its type rather than its lower
/// bounds: when it has no lower bound, and, as in K2's
/// `ResultTypeResolver.isSuitableType`, when the lower bounds say no more than
/// `Nothing` beside an upper bound that holds for them. `Nothing?` yields to
/// an upper bound of the call, as in `val s: String? = id(null)`, but not to
/// the declared bounds alone, and a reified parameter takes neither `Nothing`
/// nor `Nothing?` while it has any upper bound.
pub(crate) fn resolved_from_upper_bounds<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    let lowers = preferring_proper(db, sess, &var.bounds.lower);
    if lowers.is_empty() {
        return true;
    }
    if !lowers.iter().all(|ty| is_nothing_type(db, *ty)) {
        return false;
    }
    let uppers: Vec<&Bound<'db>> = var
        .bounds
        .upper
        .iter()
        .filter(|bound| sess.is_ground(db, bound.ty))
        .collect();
    let outranked = if var.reified {
        !uppers.is_empty()
    } else {
        lowers
            .iter()
            .any(|ty| ty.nullability(db) != Nullability::NotNull)
            && uppers
                .iter()
                .any(|bound| !bound.source.is_from_declared_bound())
    };
    outranked
        && uppers.iter().all(|bound| !is_nothing_type(db, bound.ty))
        && lowers
            .iter()
            .all(|ty| fits_upper_bounds(db, sess, var, *ty))
}

/// Whether `ty` is a subtype of each proper upper bound of `var`.
fn fits_upper_bounds<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    ty: Type<'db>,
) -> bool {
    var.bounds
        .upper
        .iter()
        .filter(|bound| sess.is_ground(db, bound.ty))
        .all(|bound| {
            reduce_ground_kotlin(
                db,
                sess.view,
                Constraint {
                    lhs: ty,
                    rhs: bound.ty,
                    rel: Rel::Subtype,
                    source: bound.source,
                },
            )
        })
}

/// A genuinely self-typed class can supply a captured argument to an
/// otherwise uninformed variable. For `class C<T : C<T>>`, the recursive
/// declared bound alone gives `C()` an existential argument `CAP : C<CAP>`.
/// Ordinary F-bounds on non-recursive class parameters (e.g. Comparable)
/// still need actual call-site information. Preserve the capture's recursive
/// identity instead of fixing the variable to a type containing itself.
fn recursive_declared_capture<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    if !var.bounds.lower.is_empty()
        || !var.bounds.equal.is_empty()
        || var
            .bounds
            .upper
            .iter()
            .any(|b| b.source != BoundSource::DeclaredBound)
    {
        return None;
    }
    var.bounds
        .upper
        .iter()
        .filter_map(|bound| self_typed_capture(db, sess, var, sess.substitute(db, bound.ty)))
        .find(|&capture| {
            let mut checker = SubtypeChecker::new(db, sess.view);
            var.bounds.upper.iter().all(|bound| {
                let expected = sess.replace_var(db, sess.substitute(db, bound.ty), var.id, capture);
                sess.is_ground(db, expected) && checker.is_subtype(capture, expected)
            })
        })
}

/// The capture `CAP : C<CAP>` that the declared bound `upper`, `C<α>` for the
/// variable `α`, gives it when `C` bounds its own parameter by itself.
fn self_typed_capture<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    upper: Type<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = upper.kind(db) else {
        return None;
    };
    if upper.nullability(db) == Nullability::Nullable
        || sess.vars_in(db, upper).iter().any(|&id| id != var.id)
    {
        return None;
    }
    let is_variable = |arg: &TypeArg<'db>| matches!(arg, TypeArg::Invariant(ty) if sess.var_of(db, *ty) == Some(var.id));
    let (index, _) = (0..).zip(args).find(|(_, arg)| is_variable(arg))?;
    let is_own_parameter = |arg: &TypeArg<'db>| {
        matches!(arg, TypeArg::Invariant(ty) if matches!(
            ty.kind(db),
            TypeKind::TypeParam { owner, index: bound_index }
                if owner == base && *bound_index == index
        ))
    };
    declared_bounds_as_written(db, sess.view, *base, index)?
        .into_iter()
        .any(|bound| {
            matches!(
                bound.kind(db),
                TypeKind::Applied { base: bound_base, args, .. }
                    if bound_base == base
                        && args.get(usize::from(index)).is_some_and(is_own_parameter)
            )
        })
        .then(|| {
            let placeholder = Type::capture_self_placeholder(db, *base, index);
            let bounds = CaptureBounds {
                index,
                upper: sess.replace_var(db, upper, var.id, placeholder),
                lower: None,
            };
            let site = CaptureSite::Resolution(var.id);
            Type::capture_group(db, *base, site, &[bounds], Nullability::NotNull)
        })?
        .pop()
}

/// Compute the common supertype of the actual lower evidence and, for a
/// flexible interval, its other endpoint. A proper upper bound may settle
/// the non-null endpoint when another proper argument supplies non-null
/// type evidence. A nullable-only argument or an untyped integer literal
/// cannot independently establish that type.
fn resolve_lowers<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let upper_ends: Vec<_> = lowers
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Flexible { upper, .. } => *upper,
            _ => *ty,
        })
        .collect();
    let actual = lower_lub(db, sess.view, &upper_ends);
    let is_evidence = |ty: &Type<'db>| {
        !matches!(ty.kind(db), TypeKind::Flexible { .. })
            && !kotlin_nullability::holds_null(db, sess.view, *ty)
            && !is_nothing_type(db, *ty)
            && !contains_integer_literal(db, *ty)
    };
    if upper_ends == lowers
        || !lowers.iter().any(is_evidence)
        || fits_upper_bounds(db, sess, var, actual)
    {
        return actual;
    }
    let lower_ends: Vec<_> = lowers
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Flexible { lower, .. } => *lower,
            _ => *ty,
        })
        .collect();
    let candidate = lower_lub(db, sess.view, &lower_ends);
    if !contains_unresolved_type(db, candidate) && fits_upper_bounds(db, sess, var, candidate) {
        candidate
    } else {
        actual
    }
}

/// Kotlin's nullable bottom contributes nullability to the lower LUB.
fn lower_lub<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, lowers: &[Type<'db>]) -> Type<'db> {
    let lub = resolve_lower_lub(db, view, lowers);
    // The lub leaves the null type out, but Kotlin's `null` is `Nothing?`,
    // whose lower bound makes the variable nullable: `T :> Nothing?, T :> Int`
    // resolves `T = Int?`. Leave `IntegerLiteral` unapproximated here so
    // `KotlinPolicy::approximate` first settles it against upper bounds (e.g.,
    // `Long?`) before applying nullability.
    if !matches!(lub.kind(db), TypeKind::IntegerLiteral(_))
        && lowers.iter().any(|t| t.is_nullable_nothing(db))
    {
        kotlin_nullable(db, view, lub)
    } else {
        lub
    }
}
