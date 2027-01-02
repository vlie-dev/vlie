// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fork points: constraints that hold in more than one way, resolved by
//! bounded backtracking over the branches of each connected component.

mod attribution;
mod budget;
mod components;
mod probing;
mod resolution;

use vlie_inference_constraints::{
    CompletionMode, Constraint, InferenceSession, KotlinCompletionMode,
};
use vlie_salsa::Db;
use vlie_type_model::Type;

use crate::scripted::{Scripted, below};

const FULL: CompletionMode = CompletionMode::Kotlin(KotlinCompletionMode::Full);

/// Gives the session the fork point `lhs <: rhs`, which holds as one of
/// `branches` does. The pair of types tells it from the others of the session.
fn fork<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &mut Scripted<'db>,
    (lhs, rhs): (Type<'db>, Type<'db>),
    branches: Vec<Constraint<'db>>,
) {
    policy.forks.push((lhs, rhs, branches));
    assert!(sess.add_constraint(db, policy, below(lhs, rhs)));
    policy.take_reduced();
}
