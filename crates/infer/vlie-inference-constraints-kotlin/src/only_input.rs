// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2's `@kotlin.internal.OnlyInputTypes` check.

use vlie_salsa::Db;
use vlie_type_hierarchy::kotlin_nullability;
use vlie_type_model::{Type, TypeKind};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::constraints::collect_type_variable_owners;
use vlie_inference_constraints::{InferVar, InferenceSession};

use crate::capture::approximate_captures;
use crate::forks::flatten_intersection;
use crate::ground::is_default_upper_bound;

/// Whether `resolved` may instantiate `var`. When a type parameter carries
/// `@OnlyInputTypes` and receives proper non-declared input bounds, the
/// resolved type must match (not widen past) at least one proper input type.
/// An integer literal type is checked by what it settles to.
pub(crate) fn satisfies_only_input_types<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    resolved: Type<'db>,
) -> bool {
    if !var.only_input_types
        || matches!(
            resolved.kind(db),
            TypeKind::Never | TypeKind::IntegerLiteral(_)
        )
    {
        return true;
    }
    let unwrap_flexible = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Flexible { lower, .. } => *lower,
        _ => ty,
    };
    let input = |b: &Bound<'db>| {
        (b.source != BoundSource::DeclaredBound && sess.is_ground(db, b.ty))
            .then(|| unwrap_flexible(b.ty))
    };
    let lower_inputs: Vec<Type<'db>> = var
        .bounds
        .lower
        .iter()
        .filter_map(input)
        .filter(|t| !matches!(t.kind(db), TypeKind::Never | TypeKind::IntegerLiteral(_)))
        .collect();
    let upper_inputs: Vec<Type<'db>> = var
        .bounds
        .upper
        .iter()
        .filter_map(input)
        .filter(|t| !is_default_upper_bound(db, *t))
        .collect();
    if lower_inputs.is_empty() && upper_inputs.is_empty() {
        return true;
    }
    let mut owners = rustc_hash::FxHashSet::default();
    for &t in lower_inputs.iter().chain(&upper_inputs).chain([&resolved]) {
        collect_type_variable_owners(db, t, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, sess.view, owners);
    let non_null = |ty: Type<'db>| kotlin_nullability::non_null(db, sess.view, ty);
    // A smart-cast input (`P & Q`) accepts a result matching any of its
    // components.
    let components = |input: Type<'db>, to_super: bool| {
        let approximated = approximate_captures(db, sess.view, input, to_super);
        flatten_intersection(db, approximated)
            .into_iter()
            .map(non_null)
    };
    let resolved = non_null(unwrap_flexible(resolved));
    lower_inputs
        .iter()
        .flat_map(|&input| components(input, true))
        .any(|component| checker.is_subtype(resolved, component))
        || upper_inputs
            .iter()
            .flat_map(|&input| components(input, false))
            .any(|component| checker.is_subtype(component, resolved))
}
