// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The exits and back edges of Kotlin loops, and the exits of Java's labeled
//! blocks and switches.

mod blocks;
mod jumps_through_try;
mod local_jumps;
mod nonlocal_jumps;
mod targets;

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir_queries::ExprId;
use vlie_inference_flow_facts::{InferenceFlow, LoopJump, NarrowTarget, Narrowing};

use crate::support::expr;

/// The loop the tests walk, and a jump in it.
const LOOP: u32 = 0;
const JUMP: u32 = 1;

/// Leave or continue the loop that is active at `depth` from here. The code
/// after the jump is dead.
fn jump(flow: &mut InferenceFlow<'_>, depth: usize, kind: LoopJump) {
    flow.record_loop_jump(depth, expr(JUMP), SmallVec::new(), kind);
    flow.end_normal_flow();
}

/// The lambdas whose calls run them in place.
fn inline<'db, const N: usize>(lambdas: [u32; N]) -> FxHashSet<ExprId<'db>> {
    lambdas.into_iter().map(expr).collect()
}

/// The places known not to be null, in their published order.
fn non_null<'db>(flow: &InferenceFlow<'db>) -> Vec<NarrowTarget<'db>> {
    let mut places: Vec<_> = flow
        .facts()
        .filter(|(_, fact)| *fact == Narrowing::NotNull)
        .map(|(place, _)| place)
        .collect();
    places.sort_by_key(NarrowTarget::root_local);
    places
}
