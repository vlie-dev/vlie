// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 variable fixation readiness (`VariableReadinessCalculator`).
//!
//! Ranks open Kotlin inference variables lexicographically across K2's
//! `TypeVariableFixationReadinessQuality` flags so variables with stronger,
//! independent, non-trivial call-site constraints fix before variables with
//! weaker or dependent constraints.

use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferVar, InferenceSession};

/// Lexicographic readiness of a Kotlin inference variable, following K2's
/// `VariableReadinessCalculator` (`TypeVariableFixationReadinessQuality`).
///
/// Field declaration order defines priority from highest to lowest (`true > false`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FixationReadiness {
    /// K2 `HAS_PROPER_CONSTRAINTS`: has a proper non-declared constraint, or
    /// a self-type-based declared upper bound.
    pub has_proper_constraints: bool,
    /// K2 `HAS_PROPER_NON_SELF_TYPE_BASED_CONSTRAINT`: has a proper
    /// non-declared constraint (not merely a self-type declared upper bound).
    pub has_proper_non_self_type_based: bool,
    /// K2 `HAS_NO_DEPENDENCIES_TO_OTHER_VARIABLES`: no compound bound mentions
    /// another open variable.
    pub has_no_dependencies_to_other_variables: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS`: has a proper non-declared
    /// constraint that is not a lower `Nothing`/`Nothing?` bound.
    pub has_proper_non_trivial_constraints: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS_OTHER_THAN_INCORPORATED_FROM_DECLARED_UPPER_BOUND`:
    /// has a proper non-trivial constraint whose source is neither a declared
    /// upper bound nor incorporated from one.
    pub has_proper_non_trivial_other_than_declared_upper: bool,
    /// K2 `REIFIED`: the type parameter is declared `reified`.
    pub reified: bool,
    /// K2 `HAS_PROPER_FLEXIBLE_LOWER_CONSTRAINT`: has a proper non-declared
    /// lower bound whose type is flexible (platform nullability).
    pub has_proper_flexible_lower_constraint: bool,
    /// K2 `HAS_PROPER_NON_ILT_CONSTRAINT`: has a proper non-declared
    /// constraint whose type does not contain an integer literal type.
    pub has_proper_non_ilt_constraint: bool,
    /// K2 `HAS_NO_EXPLICIT_LOWER_NOTHING_CONSTRAINT`: has no lower bound whose
    /// type constructor is `Nothing` (`Nothing` or `Nothing?`).
    pub has_no_explicit_lower_nothing_constraint: bool,
    /// K2 `HAS_PROPER_EQUALITY_CONSTRAINT`: has a proper non-declared equality
    /// bound.
    pub has_proper_equality_constraint: bool,
    /// K2 `HAS_PROPER_NON_NOTHING_NON_UPPER_CONSTRAINT`: has a proper
    /// non-declared lower or equality bound whose type constructor is not
    /// `Nothing` (`Nothing` or `Nothing?`).
    pub has_proper_non_nothing_non_upper_constraint: bool,
}

/// Computes K2's [`FixationReadiness`] for `var` within `sess`.
pub fn fixation_readiness<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> FixationReadiness {
    let mut has_proper_arg = false;
    let mut has_dep = false;
    let mut has_proper_non_trivial = false;
    let mut has_proper_non_trivial_other_than_declared_upper = false;
    let mut has_proper_flexible_lower = false;
    let mut has_proper_non_ilt = false;
    let mut has_explicit_lower_nothing = false;
    let mut has_proper_equality = false;
    let mut has_proper_non_nothing_non_upper = false;

    for b in var.bounds.all() {
        let is_lower = b.kind == BoundKind::Lower;
        if is_lower && !has_explicit_lower_nothing && is_nothing_type(db, b.ty) {
            has_explicit_lower_nothing = true;
        }
        let is_ground = sess.is_ground(db, b.ty);
        if !is_ground {
            if !has_dep
                && !matches!(b.ty.kind(db), TypeKind::InferVar { .. })
                && mentions_other_open_var(db, sess, b.ty, var.id)
            {
                has_dep = true;
            }
            continue;
        }
        if b.source == BoundSource::DeclaredBound {
            continue;
        }
        has_proper_arg = true;
        let is_nothing = if !has_proper_non_trivial
            || !has_proper_non_trivial_other_than_declared_upper
            || (!has_proper_non_nothing_non_upper
                && matches!(b.kind, BoundKind::Lower | BoundKind::Equal))
        {
            is_nothing_type(db, b.ty)
        } else {
            false
        };
        if !has_proper_non_trivial && !(is_lower && is_nothing) {
            has_proper_non_trivial = true;
        }
        if !has_proper_non_trivial_other_than_declared_upper
            && b.source != BoundSource::IncorporatedFromDeclaredBound
            && !(is_lower && is_nothing)
            && !(b.kind == BoundKind::Upper && is_nullable_any(db, b.ty))
        {
            has_proper_non_trivial_other_than_declared_upper = true;
        }
        if is_lower && !has_proper_flexible_lower && is_flexible(db, b.ty) {
            has_proper_flexible_lower = true;
        }
        if !has_proper_non_ilt && !contains_integer_literal(db, b.ty) {
            has_proper_non_ilt = true;
        }
        if b.kind == BoundKind::Equal {
            has_proper_equality = true;
            if !has_proper_non_nothing_non_upper && !is_nothing {
                has_proper_non_nothing_non_upper = true;
            }
        } else if is_lower && !has_proper_non_nothing_non_upper && !is_nothing {
            has_proper_non_nothing_non_upper = true;
        }
    }

    let all_proper_self_type_based = !has_proper_arg && has_self_type_declared_bound(db, sess, var);

    FixationReadiness {
        has_proper_constraints: has_proper_arg || all_proper_self_type_based,
        has_proper_non_self_type_based: has_proper_arg,
        has_no_dependencies_to_other_variables: !has_dep,
        has_proper_non_trivial_constraints: has_proper_non_trivial,
        has_proper_non_trivial_other_than_declared_upper,
        reified: var.reified,
        has_proper_flexible_lower_constraint: has_proper_flexible_lower,
        has_proper_non_ilt_constraint: has_proper_non_ilt,
        has_no_explicit_lower_nothing_constraint: !has_explicit_lower_nothing,
        has_proper_equality_constraint: has_proper_equality,
        has_proper_non_nothing_non_upper_constraint: has_proper_non_nothing_non_upper,
    }
}

/// Whether `var` has a proper declared upper bound — used as a fallback in
/// `KotlinPolicy::next_to_fix` only when no open variable has any proper
/// non-declared constraint.
pub fn has_proper_declared_upper_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    var.bounds
        .upper
        .iter()
        .any(|b| sess.is_ground(db, b.ty) && b.source == BoundSource::DeclaredBound)
}

/// Whether `ty` is `kotlin.Any?`.
fn is_nullable_any<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) == Nullability::Nullable
}

/// Whether `ty`'s type constructor is `kotlin.Nothing` (`Nothing` or `Nothing?`).
pub(super) fn is_nothing_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let mut ty = ty;
    while let TypeKind::Flexible { upper, .. } = ty.kind(db) {
        ty = *upper;
    }
    matches!(ty.kind(db), TypeKind::Never) || ty.is_bare(db, WellKnownType::KotlinNothing)
}

/// Whether `ty` is a flexible (Java platform) type.
fn is_flexible<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(ty.kind(db), TypeKind::Flexible { .. }) || ty.nullability(db) == Nullability::Unknown
}

/// Whether `ty` is or contains an [`TypeKind::IntegerLiteral`].
pub fn contains_integer_literal<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::IntegerLiteral(_) => return true,
        TypeKind::Applied { args, outer, .. } if args.is_empty() && outer.is_none() => {
            return false;
        }
        TypeKind::Applied { .. }
        | TypeKind::Array(_)
        | TypeKind::Function { .. }
        | TypeKind::Intersection(_)
        | TypeKind::Flexible { .. }
        | TypeKind::Captured { .. } => {}
        _ => return false,
    }
    let mut work = vec![ty];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(current) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::IntegerLiteral(_) => return true,
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => work.extend(captured.capture_bounds()),
            _ => {}
        }
    }
    false
}

/// Whether `var` has a declared upper bound whose class declares a recursive
/// type parameter (such as `interface Self<S : Self<S>>` or `Enum<E : Enum<E>>`),
/// mentioning no other open variable — matching K2's
/// `isProperSelfTypeConstraint` (`hasRecursiveTypeParametersWithGivenSelfType`).
/// A non-recursive generic class such as `Comparable<T>` does not qualify.
fn has_self_type_declared_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    var.bounds.upper.iter().any(|b| {
        b.source == BoundSource::DeclaredBound
            && !mentions_other_open_var(db, sess, b.ty, var.id)
            && (crate::recursive_receiver_capture(db, b.ty)
                || class_has_recursive_type_param(db, sess.view, b.ty))
    })
}

/// Whether `ty` is an applied class type whose declaration has a type parameter
/// bounded by that class itself (e.g., `Self<S : Self<S>>`, `Enum<E : Enum<E>>`).
fn class_has_recursive_type_param<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    let count = vlie_hir_queries::class_type_params(db, view, *base).len();
    (0..count).any(|index| {
        let Ok(index) = u16::try_from(index) else {
            return false;
        };
        vlie_type_hierarchy::declared_bounds::type_param_bound_classes(db, view, *base, index)
            .iter()
            .any(|bound| bound == base || bound.fqn(db) == base.fqn(db))
    })
}

/// Whether `ty` mentions an open variable of `sess` other than `self_id`.
fn mentions_other_open_var<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    ty: Type<'db>,
    self_id: InferVarId,
) -> bool {
    sess.vars_in(db, ty)
        .into_iter()
        .any(|other| other != self_id && sess.var(other).is_some_and(|v| v.instantiation.is_none()))
}
