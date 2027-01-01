// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 type-variable direction calculation (`TypeVariableDirectionCalculator`)
//! and shared Kotlin type-variance walking.
//!
//! Determines whether a Kotlin inference variable resolves from its
//! lower bounds first (`ResolveDirection::ToSubtype` or
//! `ResolveDirection::Unknown`) or from its upper bounds first
//! (`ResolveDirection::ToSupertype`) based on its effective variance
//! in the call's return type and dependent bounds.

use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeArg, TypeKind};

use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::bounds::Bound;

/// Direction in which `KotlinPolicy::resolve` prefers bounds when resolving an
/// open inference variable.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResolveDirection {
    /// Variable occurs only covariantly: prefer lower bounds (least upper
    /// bound) before upper bounds.
    ToSubtype,
    /// Variable occurs only contravariantly: prefer upper bounds (greatest
    /// lower bound / intersection) before lower bounds.
    ToSupertype,
    /// Variable occurs invariantly, in both covariant and contravariant
    /// positions, or not at all in the return type: prefer lower bounds first.
    Unknown,
}

/// Monotone lattice of effective variance positions reached for a variable.
///
/// Each bit flips from `false` to `true` at most once during the fixpoint, and
/// each bit triggers its own monotone outgoing propagation, guaranteeing an
/// order-independent unique least fixpoint (`REQ-2403`) that terminates cleanly
/// on cyclic bounds (`REQ-9889`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct DirectionBits {
    covariant: bool,
    contravariant: bool,
    invariant: bool,
}

impl DirectionBits {
    fn to_direction(self) -> ResolveDirection {
        match (self.covariant, self.contravariant, self.invariant) {
            (true, false, false) => ResolveDirection::ToSubtype,
            (false, true, false) => ResolveDirection::ToSupertype,
            _ => ResolveDirection::Unknown,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DirectionBit {
    Covariant,
    Contravariant,
    Invariant,
}

/// Computes K2's [`ResolveDirection`] for `var_id` from `sess.return_type()`
/// and transitive directional bounds as an order-independent monotone fixpoint
/// (`REQ-2403`) with explicit worklist traversal and cycle protection
/// (`REQ-9889`).
pub fn resolve_direction<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var_id: InferVarId,
) -> ResolveDirection {
    let Some(return_type) = sess.return_type() else {
        return ResolveDirection::Unknown;
    };
    let return_type = sess.substitute(db, return_type);
    if sess.is_ground(db, return_type) {
        return ResolveDirection::Unknown;
    }

    let mut bits: FxHashMap<InferVarId, DirectionBits> = FxHashMap::default();
    let mut work: VecDeque<(InferVarId, DirectionBit)> = VecDeque::new();

    let mut collected: Vec<(InferVarId, Variance)> = Vec::new();
    walk_type_variances(db, sess, return_type, Variance::Covariant, &mut collected);
    for (id, variance) in collected.drain(..) {
        record_variance(&mut bits, &mut work, id, variance);
    }

    while let Some((id, bit)) = work.pop_front() {
        db.unwind_if_revision_cancelled();
        let Some(var) = sess.var(id) else {
            continue;
        };
        let (prop_variance, extra_bounds): (Variance, &[Bound<'db>]) = match bit {
            DirectionBit::Covariant => (Variance::Covariant, &var.bounds.lower),
            DirectionBit::Contravariant => (Variance::Contravariant, &var.bounds.upper),
            DirectionBit::Invariant => (Variance::Invariant, &[]),
        };
        for bound in var.bounds.equal.iter().chain(extra_bounds.iter()) {
            if sess.is_ground(db, bound.ty) {
                continue;
            }
            collected.clear();
            walk_type_variances(db, sess, bound.ty, prop_variance, &mut collected);
            for (other, variance) in collected.drain(..) {
                record_variance(&mut bits, &mut work, other, variance);
            }
        }
    }

    bits.get(&var_id)
        .copied()
        .unwrap_or_default()
        .to_direction()
}

fn record_variance(
    bits: &mut FxHashMap<InferVarId, DirectionBits>,
    work: &mut VecDeque<(InferVarId, DirectionBit)>,
    id: InferVarId,
    variance: Variance,
) {
    let entry = bits.entry(id).or_default();
    match variance {
        Variance::Covariant if !entry.covariant => {
            entry.covariant = true;
            work.push_back((id, DirectionBit::Covariant));
        }
        Variance::Contravariant if !entry.contravariant => {
            entry.contravariant = true;
            work.push_back((id, DirectionBit::Contravariant));
        }
        Variance::Invariant if !entry.invariant => {
            entry.invariant = true;
            work.push_back((id, DirectionBit::Invariant));
        }
        _ => {}
    }
}

/// Walks `root` iteratively with effective declaration-site and use-site
/// variance, pushing `(id, effective_variance)` into `out` for every open
/// inference variable encountered.
pub(super) fn walk_type_variances<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    root: Type<'db>,
    root_variance: Variance,
    out: &mut Vec<(InferVarId, Variance)>,
) {
    let mut work: Vec<(Type<'db>, Variance)> = vec![(root, root_variance)];
    let mut visited: FxHashSet<(Type<'db>, Variance)> = FxHashSet::default();
    while let Some((ty, outer)) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !visited.insert((ty, outer)) {
            continue;
        }
        if let Some(id) = sess.any_var_of(db, ty)
            && sess.var(id).is_some_and(|v| v.instantiation.is_none())
        {
            out.push((id, outer));
            continue;
        }
        match ty.kind(db) {
            TypeKind::Applied {
                base,
                args,
                outer: enclosing,
            } => {
                if let Some(enclosing) = enclosing {
                    work.push((*enclosing, outer));
                }
                if !args.is_empty() {
                    let params = vlie_hir_queries::class_type_params(db, sess.view, *base);
                    for (pos, arg) in args.iter().enumerate() {
                        let Some(inner) = arg.inner() else {
                            continue;
                        };
                        let declared = params
                            .get(pos)
                            .map_or(Variance::Invariant, |tp| tp.variance);
                        let effective = composite_variance(outer, declared, arg);
                        work.push((inner, effective));
                    }
                }
            }
            TypeKind::Array(elem) => {
                work.push((*elem, Variance::Invariant));
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                let flipped = reverse_variance(outer);
                if let Some(recv) = receiver {
                    work.push((*recv, flipped));
                }
                for param in params.iter() {
                    work.push((*param, flipped));
                }
                work.push((*ret, outer));
            }
            TypeKind::Intersection(parts) => {
                for part in parts.iter() {
                    work.push((*part, outer));
                }
            }
            TypeKind::Flexible { lower, upper } => {
                work.push((*lower, outer));
                work.push((*upper, outer));
            }
            TypeKind::Captured {
                upper,
                lower,
                siblings,
                ..
            } => {
                let bounds = std::iter::once((*upper, *lower)).chain(
                    siblings
                        .iter()
                        .map(|sibling| (sibling.upper, sibling.lower)),
                );
                for (upper, lower) in bounds {
                    work.push((upper, outer));
                    work.extend(lower.map(|lower| (lower, reverse_variance(outer))));
                }
            }
            _ => {}
        }
    }
}

fn reverse_variance(v: Variance) -> Variance {
    match v {
        Variance::Covariant => Variance::Contravariant,
        Variance::Contravariant => Variance::Covariant,
        Variance::Invariant => Variance::Invariant,
    }
}

fn composite_variance(outer: Variance, declared: Variance, arg: &TypeArg<'_>) -> Variance {
    let arg_variance = match arg {
        TypeArg::Invariant(_) => Variance::Invariant,
        TypeArg::Covariant(_) => Variance::Covariant,
        TypeArg::Contravariant(_) => Variance::Contravariant,
        TypeArg::Star => return Variance::Invariant,
    };
    let effective = match (declared, arg_variance) {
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
