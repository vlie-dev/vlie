// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for inference and the generic-resolution hot path
//! (ADR-0406).
//!
//! Per-file wall time mixes two independent quantities: how many generic call
//! sites a body contains, and what one of them costs. Normalizing on bodies
//! cannot separate them — `Tuple0Test` costs 4.57 ms/body against
//! `Tuple0.java`'s 0.14 at the same (zero) arity of the type under test, and
//! the difference is not a per-body constant but the assertion framework's own
//! generic calls (`assertThat` is `<T> ObjectAssert<T> assertThat(T)`). The
//! unit of cost is the **generic call site**, so that is what has to be
//! counted before any ms figure means anything.
//!
//! These also settle the mechanism, which a profiler would only suggest.
//! Cost grows as roughly n^1.87 in arity, and a quadratic does not come from
//! pairwise subtyping being inherently quadratic — one pass over type
//! arguments is linear. A square appears when the pass runs *once per type
//! argument*. So the prediction is that
//! [`crate::parameterized_supertypes`] calls per generic call site grow with
//! arity today, and become constant once it is memoized per type. That is a
//! sharper statement than a flame graph gives, and it survives as a regression
//! invariant — see `project/research/RES-0240-parallel-analysis-plan.md`.
//!
//! Read them as project totals only. `vlie check` forces every body's
//! inference before it collects any file's diagnostics, so a window around one
//! file's collection sees none of the call-site work, which is why a per-file
//! reading once showed `generic_call_sites`, `call_sites` and
//! `parameterized_supertypes` at 0 on every hikaricp file.

vlie_common::work_counters! {
    BODIES_INFERRED (Inference) => "bodies_inferred", "Executions of the per-body inference query.";
    LOWERING_FACTS_BODIES (Inference) => "lowering_facts_bodies", "Executions of the opt-in body_lowering_facts query.";
    CYCLE_SEEDS (Inference) => "cycle_seeds", "Fixpoint seeds a Salsa cycle forced in inference.";
    CALL_SITES (Inference) => "call_sites", "Call-signature resolutions, generic or not.";
    GENERIC_CALL_SITES (Inference) => "generic_call_sites", "Generic signature instantiations: a call whose callee declares type parameters.";
    PARAMETERIZED_SUPERTYPES (Inference) => "parameterized_supertypes", "Computations of `parameterized_supertypes`, memo hits excluded.";
    SUBTYPE_CHECKS (Inference) => "subtype_checks", "Invocations of the subtype checker's entry point.";
    ESCAPED_SOLVER_STATE (Inference) => "escaped_solver_state", "Types holding an inference variable or a transient capture that reached an inference result, replaced by `Error` (ADR-0872).";
}

/// Total per-body inference executions in this process.
pub fn bodies_inferred() -> u64 {
    BODIES_INFERRED.get()
}

/// Total opt-in `body_lowering_facts` query executions in this process.
pub fn lowering_facts_bodies() -> u64 {
    LOWERING_FACTS_BODIES.get()
}

/// Record one call-signature resolution.
///
/// Counts *invocations*, not distinct syntactic call sites: a site can be
/// resolved more than once (two-pass argument scheduling, overload
/// disambiguation). That is the right denominator here anyway — it reflects
/// work attempted, which is what the wall time measures.
pub(crate) fn record_call_site() {
    CALL_SITES.incr();
}

/// Record one generic signature instantiation — a call site whose callee
/// declares type parameters.
pub(crate) fn record_generic_call_site() {
    GENERIC_CALL_SITES.incr();
}

/// Record one `parameterized_supertypes` invocation.
pub(crate) fn record_parameterized_supertypes() {
    PARAMETERIZED_SUPERTYPES.incr();
}
