// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2's fork points: a constraint whose left side holds in several ways.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_type_hierarchy::declared_bounds::{
    declared_bound_types, type_param_bound_classes, type_param_bound_siblings,
};
use vlie_type_model::{Type, TypeKind};
use vlie_type_relations::subtype_checker::glb;

use vlie_inference_constraints::{Constraint, ForkPoint, InferenceSession, Reduced};

use crate::reduction::reduce;

/// Flatten nested `TypeKind::Intersection` components in left-to-right order
/// using an explicit stack so deeply nested intersections stay stack-safe,
/// preserving definitely non-null `T & Any` intersections intact.
pub(crate) fn flatten_intersection<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<Type<'db>> {
    let mut parts = Vec::new();
    let mut stack = vec![ty];
    while let Some(current) = stack.pop() {
        if let TypeKind::Intersection(inner) = current.kind(db)
            && !glb::is_definitely_non_null(db, current)
        {
            stack.extend(inner.iter().rev());
        } else {
            parts.push(current);
        }
    }
    parts
}

/// Dry-run each candidate `lhs` for `c`: if 0 succeed return `false`; if 1
/// succeeds emit its reduced bounds and forks directly; if 2 or more succeed
/// record a [`ForkPoint`] so the solver commits the first consistent branch
/// once non-fork constraints are incorporated.
pub(crate) fn reduce_fork_candidates<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    candidates: impl IntoIterator<Item = Type<'db>>,
    out: &mut Reduced<'db>,
) -> bool {
    let mut branches = Vec::new();
    let mut last = None;
    for lhs in candidates {
        let branch = Constraint { lhs, ..c };
        let mut local = Reduced::default();
        if reduce(db, sess, branch, &mut local) {
            branches.push(branch);
            last = Some(local);
        }
    }
    let Some(last) = last else {
        return false;
    };
    if branches.len() == 1 {
        out.extend(last);
    } else {
        out.push_fork(ForkPoint {
            origin: c,
            branches,
        });
    }
    true
}

/// Cycle-safe transitive bound reduction for a declared type parameter
/// `owner[index]` carrying sibling bounds or two or more upper bounds
/// (`where S : A<Int>, S : SubA` or cyclic `where S : T, S : U, U : S`).
/// Collects all transitive class bounds iteratively with a visited set so
/// cyclic sibling chains cannot overflow the stack (`REQ-9889`). Returns
/// `None` when the parameter has a single direct non-sibling bound so normal
/// single-bound reduction applies.
pub(crate) fn reduce_multi_bound_type_param<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    owner: TypeId<'db>,
    index: u16,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    let params = vlie_hir_queries::class_type_params(db, sess.view, owner);
    let declared = |index: u16| params.get(usize::from(index)).map(|tp| tp.bounds.len());
    if declared(index)? < 2 && type_param_bound_siblings(db, sess.view, owner, index).is_empty() {
        return None;
    }

    let mut work = vec![index];
    let mut visited = FxHashSet::default();
    let mut class_bounds: Vec<Type<'db>> = Vec::new();
    while let Some(index) = work.pop() {
        if !visited.insert(index) {
            continue;
        }
        let classes = type_param_bound_classes(db, sess.view, owner, index);
        let siblings = type_param_bound_siblings(db, sess.view, owner, index);
        let bounds = declared_bound_types(db, sess.view, owner, index).filter(|bounds| {
            bounds.len() == classes.len() && Some(classes.len() + siblings.len()) >= declared(index)
        });
        // A bound that can't be read could be the one that fits.
        let Some(bounds) = bounds else {
            return Some(true);
        };
        work.extend(siblings.iter().rev());
        for bound in bounds {
            if !class_bounds.contains(&bound) {
                class_bounds.push(bound);
            }
        }
    }

    Some(reduce_fork_candidates(db, sess, c, class_bounds, out))
}
