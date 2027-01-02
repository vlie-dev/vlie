// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 completion-mode calculation (`CompletionModeCalculator`).
//!
//! Decides whether a nested Kotlin call in argument position without a
//! proper expected type can run
//! [`vlie_inference_constraints::KotlinCompletionMode::Full`] immediately or must
//! stay in [`vlie_inference_constraints::KotlinCompletionMode::Partial`] so the
//! enclosing call can still constrain its return-type variables.

use std::collections::VecDeque;
use std::collections::hash_map::Entry;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeArg, TypeKind};

use crate::readiness::is_nothing_type;
use crate::reduction::non_null_variable;
use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferVar, InferenceSession, KotlinCompletionMode};

/// Required constraint direction for a return-type-reachable variable before
/// full completion is safe without seeing the enclosing call's expected type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FixationDirection {
    /// Covariant (`out`) position: the enclosing call can only add upper
    /// bounds `α <: Expected`, so a proper lower or equality bound is enough.
    ToSubtype,
    /// Invariant or contravariant (`in`) position: the enclosing call may
    /// constrain `α` by equality or from below, so only a proper equality
    /// bound is enough.
    Equality,
}

/// Computes K2's `FULL` vs `PARTIAL` mode for a nested Kotlin call whose
/// substituted return type is `return_type`, assuming `sess` has already
/// incorporated its argument constraints.
///
/// K2's `computeDirections` walks the return type, and then the constraints
/// of each variable it finds, once per variable, each as a covariant type.
pub fn compute_completion_mode<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    return_type: Type<'db>,
) -> KotlinCompletionMode {
    let mut directions: FxHashMap<InferVarId, (&InferVar<'db>, FixationDirection)> =
        FxHashMap::default();
    let mut types = VecDeque::from([sess.substitute(db, return_type)]);
    while let Some(ty) = types.pop_front() {
        for (var, variance) in type_variances(db, sess, ty) {
            let direction = match variance {
                Variance::Covariant => FixationDirection::ToSubtype,
                Variance::Contravariant | Variance::Invariant => FixationDirection::Equality,
            };
            match directions.entry(var.id) {
                Entry::Vacant(entry) => {
                    entry.insert((var, direction));
                    types.extend(var.bounds.all().map(|bound| bound.ty));
                }
                Entry::Occupied(mut entry) => {
                    if direction == FixationDirection::Equality {
                        entry.get_mut().1 = direction;
                    }
                }
            }
        }
    }

    if directions
        .values()
        .all(|(var, direction)| has_required_proper_constraint(db, sess, var, *direction))
    {
        KotlinCompletionMode::Full
    } else {
        KotlinCompletionMode::Partial
    }
}

/// Mirrors K2's `CalculatorForNestedCall.hasProperConstraint`:
/// - `ToSubtype` accepts a proper non-declared lower or equality bound;
/// - `Equality` requires a proper non-declared equality bound;
/// - If any qualifying bound is an integer literal type, a non-`Nothing`
///   non-ILT proper bound is also required so integer literals are not pinned
///   to `Int` before an outer target (such as `Long`) constrains them.
fn has_required_proper_constraint<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    direction: FixationDirection,
) -> bool {
    let mut literal = false;
    let mut nothing = false;
    for bound in var.bounds.all() {
        let qualifies = match bound.kind {
            BoundKind::Equal => true,
            BoundKind::Lower => direction == FixationDirection::ToSubtype,
            BoundKind::Upper => false,
        };
        if !qualifies || bound.source == BoundSource::DeclaredBound || !sess.is_ground(db, bound.ty)
        {
            continue;
        }
        if matches!(bound.ty.kind(db), TypeKind::IntegerLiteral(_)) {
            literal = true;
        } else if is_nothing_type(db, bound.ty) {
            nothing = true;
        } else {
            return true;
        }
    }
    nothing && !literal
}

/// Every open inference variable in `root`, a type in covariant position, with
/// the effective variance of its occurrence by the declaration-site and
/// use-site variance around it. K2 walks the type arguments alone, of the lower
/// end of a flexible type, so neither the parts of an intersection nor the
/// bounds of a captured type count.
fn type_variances<'a, 'db>(
    db: &'db dyn Db,
    sess: &'a InferenceSession<'db>,
    root: Type<'db>,
) -> Vec<(&'a InferVar<'db>, Variance)> {
    let mut found = Vec::new();
    let mut work: Vec<(Type<'db>, Variance)> = vec![(root, Variance::Covariant)];
    let mut visited: FxHashSet<(Type<'db>, Variance)> = FxHashSet::default();
    while let Some((ty, outer)) = work.pop() {
        db.unwind_if_revision_cancelled();
        if sess.is_ground(db, ty) || !visited.insert((ty, outer)) {
            continue;
        }
        if let Some(var) = sess.any_var_of(db, ty).and_then(|id| sess.var(id)) {
            found.push((var, outer));
            continue;
        }
        match ty.kind(db) {
            TypeKind::Applied {
                base,
                args,
                outer: enclosing,
            } => {
                work.extend(enclosing.map(|enclosing| (enclosing, outer)));
                let params = vlie_hir_queries::class_type_params(db, sess.view, *base);
                for (pos, arg) in args.iter().enumerate() {
                    let declared = params
                        .get(pos)
                        .map_or(Variance::Invariant, |tp| tp.variance);
                    work.extend(
                        arg.inner()
                            .map(|inner| (inner, composite_variance(outer, declared, arg))),
                    );
                }
            }
            TypeKind::Array(elem) => work.push((*elem, Variance::Invariant)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                let flipped = reverse_variance(outer);
                work.extend(receiver.iter().chain(params).map(|param| (*param, flipped)));
                work.push((*ret, outer));
            }
            TypeKind::Intersection(_) => {
                work.extend(non_null_variable(db, ty).map(|variable| (variable, outer)));
            }
            TypeKind::Flexible { lower, .. } => work.push((*lower, outer)),
            TypeKind::Captured { .. }
            | TypeKind::Never
            | TypeKind::Unit
            | TypeKind::Primitive(_)
            | TypeKind::IntegerLiteral(_)
            | TypeKind::TypeParam { .. }
            | TypeKind::InferVar { .. }
            | TypeKind::Error => {}
        }
    }
    found
}

fn reverse_variance(v: Variance) -> Variance {
    match v {
        Variance::Covariant => Variance::Contravariant,
        Variance::Contravariant => Variance::Covariant,
        Variance::Invariant => Variance::Invariant,
    }
}

/// The variance of the argument `arg` of a parameter declared `declared`, in a
/// type whose own position is `outer`.
fn composite_variance(outer: Variance, declared: Variance, arg: &TypeArg<'_>) -> Variance {
    let projection = match arg {
        TypeArg::Covariant(_) => Variance::Covariant,
        TypeArg::Contravariant(_) => Variance::Contravariant,
        TypeArg::Invariant(_) | TypeArg::Star => Variance::Invariant,
    };
    let effective = match (declared, projection) {
        (Variance::Invariant, v) | (v, Variance::Invariant) => v,
        (a, b) if a == b => a,
        _ => Variance::Invariant,
    };
    match outer {
        Variance::Invariant => Variance::Invariant,
        Variance::Covariant => effective,
        Variance::Contravariant => reverse_variance(effective),
    }
}
