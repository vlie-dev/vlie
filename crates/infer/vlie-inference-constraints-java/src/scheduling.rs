// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which variable to solve next (javac's `GraphSolver`).

use rustc_hash::FxHashMap;
use vlie_inference_constraints::{Bound, InferVar, InferenceSession};
use vlie_salsa::Db;
use vlie_type_model::graph::strongly_connected_components;
use vlie_type_model::{InferVarId, Type, TypeKind};

/// The open variable to solve next, `None` with none open.
pub(crate) fn next_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
) -> Option<InferVarId> {
    let unsolved: Vec<&InferVar<'db>> = sess.open_vars().collect();
    let depends = dependencies(db, sess, &unsolved);
    let component = strongly_connected_components(&depends);
    // A component is ready when none of its variables depends on a
    // variable outside it: javac's `GraphSolver` solves such a node
    // first, so `PriorityQueue.of(Tuple.of(1, "a"), Tuple.of(2, "b"))`
    // fixes each `of`'s `T1` and `T2`, which depend only on each other,
    // before the `T` whose lower bounds name them, and `T` is the
    // `Tuple2<Integer, String>` their instantiations make.
    let mut ready = vec![true; unsolved.len()];
    for (edges, &own) in depends.iter().zip(&component) {
        ready[own] &= edges.iter().all(|&j| component[j] == own);
    }
    // A variable with no bounds at all is a ready component of its own
    // that nothing informs; one with bounds goes first.
    let chosen = (0..unsolved.len())
        .filter(|&i| ready[component[i]])
        .min_by_key(|&i| (unsolved[i].bounds.is_empty(), i))
        .map(|i| component[i])?;
    (0..unsolved.len())
        .filter(|&i| component[i] == chosen)
        .max_by_key(|&i| (readiness(db, sess, unsolved[i]), std::cmp::Reverse(i)))
        .map(|i| unsolved[i].id)
}

/// The variables of `unsolved` each of them depends on, by position.
///
/// javac's `BOUND` dependency edge, as JLS 18.4 draws it: `v` depends
/// on `o` when one of `v`'s bounds mentions `o`, unless `v` is a
/// capture variable, whose bounds make `o` depend on it instead, and a
/// capture variable depends on every variable its capture bound
/// mentions. Incorporation keeps a bound between two variables on
/// both, so such a bound is an edge each way. And javac's `STUCK`
/// edge: an output of a lambda or method reference still waiting
/// depends on its inputs.
fn dependencies<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    unsolved: &[&InferVar<'db>],
) -> Vec<Vec<usize>> {
    let position: FxHashMap<InferVarId, usize> = unsolved
        .iter()
        .enumerate()
        .map(|(i, v)| (v.id, i))
        .collect();
    let unsolved_in = |t: Type<'db>| {
        sess.vars_in(db, t)
            .into_iter()
            .filter_map(|o| position.get(&o).copied())
    };
    let mut depends: Vec<Vec<usize>> = vec![Vec::new(); unsolved.len()];
    for (i, v) in unsolved.iter().enumerate() {
        let inputs = sess.stuck_inputs_of(v.id);
        depends[i].extend(inputs.iter().filter_map(|input| position.get(input)));
        if let Some(capture) = &v.capture {
            depends[i].extend(
                capture
                    .wildcard
                    .inner()
                    .into_iter()
                    .chain(capture.declared)
                    .flat_map(|ty| unsolved_in(sess.substitute(db, ty))),
            );
            for other in v.bounds.all().flat_map(|b| unsolved_in(b.ty)) {
                depends[other].push(i);
            }
        } else {
            depends[i].extend(v.bounds.all().flat_map(|b| unsolved_in(b.ty)));
        }
    }
    depends
}

/// How soon `v` is solved within its component. javac's `solveBasic`
/// instantiates each variable whose bounds a step accepts, proper bounds
/// alone, before any other: one bounded by a proper equality, then by a
/// proper lower bound, then by a proper upper bound, so a variable whose
/// bounds still name another of the component waits for that one. A lower
/// bound of the bottom type says nothing, and no step takes it.
fn readiness<'db>(db: &'db dyn Db, sess: &InferenceSession<'db>, v: &InferVar<'db>) -> u8 {
    let proper = |b: &Bound<'db>| sess.is_ground(db, b.ty);
    let informing = |b: &Bound<'db>| proper(b) && !matches!(b.ty.kind(db), TypeKind::Never);
    if v.bounds.equal.iter().any(proper) {
        3
    } else if v.bounds.lower.iter().any(informing) {
        2
    } else if v.bounds.upper.iter().any(proper) {
        1
    } else {
        0
    }
}
