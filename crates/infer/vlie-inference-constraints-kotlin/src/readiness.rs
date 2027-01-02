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
use vlie_type_views::kotlin_view::type_graph_all;

use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferVar, InferenceSession};

use crate::self_type::is_self_typed_bound;

/// Lexicographic readiness of a Kotlin inference variable, following K2's
/// `VariableReadinessCalculator` (`TypeVariableFixationReadinessQuality`).
///
/// Field declaration order defines priority from highest to lowest (`true > false`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FixationReadiness {
    /// K2 `HAS_PROPER_CONSTRAINTS`: has a proper non-declared constraint, or
    /// a self-type-based declared upper bound.
    pub(crate) has_proper_constraints: bool,
    /// K2 `HAS_PROPER_NON_SELF_TYPE_BASED_CONSTRAINT`: has a proper
    /// non-declared constraint (not merely a self-type declared upper bound).
    pub(crate) has_proper_non_self_type_based: bool,
    /// K2 `HAS_NO_DEPENDENCIES_TO_OTHER_VARIABLES`: no bound with type
    /// arguments mentions another open variable.
    pub(crate) has_no_dependencies_to_other_variables: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS`: has a proper non-declared
    /// constraint that is not a lower `Nothing`/`Nothing?` bound.
    pub(crate) has_proper_non_trivial_constraints: bool,
    /// K2 `HAS_PROPER_NON_TRIVIAL_CONSTRAINTS_OTHER_THAN_INCORPORATED_FROM_DECLARED_UPPER_BOUND`:
    /// has a proper non-trivial constraint whose source is neither a declared
    /// upper bound nor incorporated from one.
    pub(crate) has_proper_non_trivial_other_than_declared_upper: bool,
    /// K2 `REIFIED`: the type parameter is declared `reified`.
    pub(crate) reified: bool,
    /// K2 `HAS_PROPER_FLEXIBLE_LOWER_CONSTRAINT`: has a proper non-declared
    /// lower bound whose type is flexible (platform nullability).
    pub(crate) has_proper_flexible_lower_constraint: bool,
    /// K2 `HAS_PROPER_NON_ILT_CONSTRAINT`: has a proper non-declared
    /// constraint whose type does not contain an integer literal type.
    pub(crate) has_proper_non_ilt_constraint: bool,
    /// K2 `HAS_NO_EXPLICIT_LOWER_NOTHING_CONSTRAINT`: has no lower bound whose
    /// type constructor is `Nothing` (`Nothing` or `Nothing?`).
    pub(crate) has_no_explicit_lower_nothing_constraint: bool,
    /// K2 `HAS_PROPER_EQUALITY_CONSTRAINT`: has a proper non-declared equality
    /// bound.
    pub(crate) has_proper_equality_constraint: bool,
    /// K2 `HAS_PROPER_NON_NOTHING_NON_UPPER_CONSTRAINT`: has a proper
    /// non-declared lower or equality bound whose type constructor is not
    /// `Nothing` (`Nothing` or `Nothing?`).
    pub(crate) has_proper_non_nothing_non_upper_constraint: bool,
}

/// Computes K2's [`FixationReadiness`] for `var` within `sess`.
pub(crate) fn fixation_readiness<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> FixationReadiness {
    let mut proper = false;
    let mut dependent = false;
    let mut non_trivial = false;
    let mut informed_by_call = false;
    let mut flexible_lower = false;
    let mut non_literal = false;
    let mut lower_nothing = false;
    let mut equality = false;
    let mut non_nothing_non_upper = false;

    for b in var.bounds.all() {
        let nothing = is_nothing_type(db, b.ty);
        let lower = b.kind == BoundKind::Lower;
        lower_nothing |= lower && nothing;
        if !sess.is_ground(db, b.ty) {
            dependent = dependent
                || has_type_arguments(db, b.ty) && mentions_other_open_var(db, sess, b.ty, var.id);
            continue;
        }
        if b.source == BoundSource::DeclaredBound {
            continue;
        }
        proper = true;
        non_trivial |= !(lower && nothing);
        informed_by_call |= b.source != BoundSource::IncorporatedFromDeclaredBound
            && !(lower && nothing)
            && !(b.kind == BoundKind::Upper && is_nullable_any(db, b.ty));
        flexible_lower |= lower && is_flexible(db, b.ty);
        non_literal = non_literal || !contains_integer_literal(db, b.ty);
        equality |= b.kind == BoundKind::Equal;
        non_nothing_non_upper |= b.kind != BoundKind::Upper && !nothing;
    }

    FixationReadiness {
        has_proper_constraints: proper || has_self_type_declared_bound(db, sess, var),
        has_proper_non_self_type_based: proper,
        has_no_dependencies_to_other_variables: !dependent,
        has_proper_non_trivial_constraints: non_trivial,
        has_proper_non_trivial_other_than_declared_upper: informed_by_call,
        reified: var.reified,
        has_proper_flexible_lower_constraint: flexible_lower,
        has_proper_non_ilt_constraint: non_literal,
        has_no_explicit_lower_nothing_constraint: !lower_nothing,
        has_proper_equality_constraint: equality,
        has_proper_non_nothing_non_upper_constraint: non_nothing_non_upper,
    }
}

/// Whether `var` has a proper declared upper bound — used as a fallback in
/// `KotlinPolicy::next_to_fix` for a variable without any proper constraint.
pub(crate) fn has_proper_declared_upper_bound<'db>(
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
pub(crate) fn is_nothing_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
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
pub(crate) fn contains_integer_literal<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    !type_graph_all(db, ty, |part, _| {
        db.unwind_if_revision_cancelled();
        !matches!(part.kind(db), TypeKind::IntegerLiteral(_))
    })
}

/// Whether `ty`, or the lower end of a flexible one, has type arguments of its
/// own. The type variables of `α & Any` and of a captured type's bounds are
/// none, so K2 counts no dependency on them.
fn has_type_arguments<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> bool {
    while let TypeKind::Flexible { lower, .. } = ty.kind(db) {
        ty = *lower;
    }
    matches!(
        ty.kind(db),
        TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. }
    )
}

/// Whether `var` has a declared upper bound with a self type, which promises a
/// type to fix `var` to, and mentions no other open variable: K2's
/// `isProperSelfTypeConstraint`. A class such as `Comparable<T>` doesn't
/// qualify.
fn has_self_type_declared_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    var.bounds.upper.iter().any(|b| {
        b.source == BoundSource::DeclaredBound
            && !mentions_other_open_var(db, sess, b.ty, var.id)
            && is_self_typed_bound(db, sess.view, b.ty)
    })
}

/// Whether `ty` mentions an open variable of `sess` other than `self_id`.
pub(crate) fn mentions_other_open_var<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    ty: Type<'db>,
    self_id: InferVarId,
) -> bool {
    sess.vars_in(db, ty)
        .into_iter()
        .any(|other| other != self_id && sess.var(other).is_some_and(|v| v.instantiation.is_none()))
}
