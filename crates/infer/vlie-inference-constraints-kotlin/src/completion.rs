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

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use crate::direction::walk_type_variances;
use crate::readiness::{contains_integer_literal, is_nothing_type};
use vlie_inference_constraints::bounds::{BoundKind, BoundSource};
use vlie_inference_constraints::{InferenceSession, KotlinCompletionMode};

/// Required constraint direction for a return-type-reachable variable before
/// full completion is safe without seeing the enclosing call's expected type.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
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
pub fn compute_completion_mode<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    return_type: Type<'db>,
) -> KotlinCompletionMode {
    let return_type = sess.substitute(db, return_type);
    if sess.is_ground(db, return_type) {
        return KotlinCompletionMode::Full;
    }

    let mut directions: FxHashMap<InferVarId, FixationDirection> = FxHashMap::default();
    let mut queued: FxHashSet<(InferVarId, FixationDirection)> = FxHashSet::default();
    let mut types_to_process: VecDeque<(Type<'db>, Variance)> = VecDeque::new();
    types_to_process.push_back((return_type, Variance::Covariant));

    while let Some((ty, variance)) = types_to_process.pop_front() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if sess.is_ground(db, ty) {
            continue;
        }
        let mut collected: Vec<(InferVarId, FixationDirection)> = Vec::new();
        collect_directions(db, sess, ty, variance, &mut collected);
        for (var_id, new_dir) in collected {
            let effective = *directions
                .entry(var_id)
                .and_modify(|old| {
                    if *old != FixationDirection::Equality && *old != new_dir {
                        *old = FixationDirection::Equality;
                    }
                })
                .or_insert(new_dir);
            if queued.insert((var_id, effective))
                && let Some(var) = sess.var(var_id)
            {
                let bound_variance = match effective {
                    FixationDirection::ToSubtype => Variance::Covariant,
                    FixationDirection::Equality => Variance::Invariant,
                };
                for bound in var.bounds.all() {
                    types_to_process.push_back((bound.ty, bound_variance));
                }
            }
        }
    }

    if directions
        .iter()
        .all(|(&var_id, &dir)| has_required_proper_constraint(db, sess, var_id, dir))
    {
        KotlinCompletionMode::Full
    } else {
        KotlinCompletionMode::Partial
    }
}

/// Walk `root` iteratively with effective variance, recording the required
/// [`FixationDirection`] for every open inference variable encountered.
fn collect_directions<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    root: Type<'db>,
    root_variance: Variance,
    out: &mut Vec<(InferVarId, FixationDirection)>,
) {
    let mut variances = Vec::new();
    walk_type_variances(db, sess, root, root_variance, &mut variances);
    out.extend(variances.into_iter().map(|(id, variance)| {
        let dir = match variance {
            Variance::Covariant => FixationDirection::ToSubtype,
            Variance::Contravariant | Variance::Invariant => FixationDirection::Equality,
        };
        (id, dir)
    }));
}

/// Mirrors K2's `CalculatorForNestedCall.hasProperConstraint`:
/// - `ToSubtype` accepts a proper non-declared lower or equality bound;
/// - `Equality` requires a proper non-declared equality bound;
/// - If any qualifying bound contains an integer literal type, a non-`Nothing`
///   non-ILT proper bound is also required so integer literals are not pinned
///   to `Int` before an outer target (such as `Long`) constrains them.
fn has_required_proper_constraint<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var_id: InferVarId,
    dir: FixationDirection,
) -> bool {
    let Some(var) = sess.var(var_id) else {
        return false;
    };
    let mut ilt_present = false;
    let mut proper_present = false;
    let mut non_nothing_proper_present = false;

    for bound in var.bounds.all() {
        if bound.source == BoundSource::DeclaredBound || !sess.is_ground(db, bound.ty) {
            continue;
        }
        let kind_ok = match dir {
            FixationDirection::ToSubtype => {
                matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
            }
            FixationDirection::Equality => bound.kind == BoundKind::Equal,
        };
        if !kind_ok {
            continue;
        }
        if contains_integer_literal(db, bound.ty) {
            ilt_present = true;
        } else if !is_nothing_type(db, bound.ty) {
            proper_present = true;
            non_nothing_proper_present = true;
        } else {
            proper_present = true;
        }
    }

    proper_present && (!ilt_present || non_nothing_proper_present)
}
