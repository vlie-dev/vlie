// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-body inference context, worklist steps, statically monomorphized
//! [`expression_walk::ExprWalk`] trait, PCLA constraint store, and refinements core.

#[cfg(test)]
use vlie_test_support as _;

/// Per-body mutable inference context and fixup.
pub mod context;
/// Worklist steps, scheduling helpers, and [`expression_walk::ExprWalk`].
pub mod expression_walk;
/// Builder-inference (PCLA) postponed constraint store.
pub mod pcla;
/// Flow-sensitive refinement graph, aliases, loops, and capture write tracking.
pub mod refinements;
/// Inference-backed resolution facts for Java enhanced `switch`.
pub mod resolution_facts;
/// Shared state records stored in [`context::InferenceContext`].
pub mod state;
/// Inference-variable unification table.
pub mod table;
/// Shared low-level helpers on [`context::InferenceContext`].
pub mod utils;
/// Link-time cold-path lowering inference provider.
pub mod walk_query_hooks;
/// Kotlin `when`-case condition analysis.
pub mod when_case;

pub use context::{InferenceContext, is_subtype_in_scope};
pub use expression_walk::{ExprWalk, PostStep, Step};
pub use state::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, ChangedMethod,
    ChangedSignatures, Coercion, CoercionKind, InferenceStage, LoweringInvocation,
    LoweringLambdaReceiver, LoweringReferenceSite, NewOverload,
};
