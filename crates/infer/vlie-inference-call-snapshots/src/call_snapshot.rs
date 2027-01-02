// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Snapshot and restore the inference state touched by a speculative call.

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_declarations::InvocationKind;
use vlie_hir_queries::{
    BindingId, Expr, ExprId, FunctionLoc, HirNode, SchemaSources, TypeName, each_child,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::{
    CallContractNarrowings, CallableRefMeta, DeferredAssignabilityKind, InferenceContext,
    Invocation, KotlinInvocationFact, PendingLocalSmartcast, UnstableSmartcast, UnstableTypeTest,
};
use vlie_inference_context::state::NestedCall;
use vlie_inference_flow_facts::{FlowNodeId, RefinementCheckpoint};

#[derive(Default)]
struct RollbackCounter {
    #[cfg(feature = "test-utils")]
    entries: usize,
}

impl RollbackCounter {
    #[inline]
    fn tick(&mut self) {
        #[cfg(feature = "test-utils")]
        {
            self.entries += 1;
        }
    }

    #[inline]
    fn commit(self, ctx: &mut InferenceContext<'_>) {
        #[cfg(feature = "test-utils")]
        {
            ctx.speculative_rollback_entries += self.entries;
        }
        #[cfg(not(feature = "test-utils"))]
        let _ = ctx;
    }
}

/// Collect every expression reachable from `call` that a speculative
/// `post_call_args` attempt can mutate: `call` itself, its syntactic
/// descendants (receiver, arguments, nested calls, branching leaves, and
/// callback bodies), plus any enclosing `SafeCall` wrapper and its receiver.
///
/// Work is bounded by the size of `call`'s subtree and never scales with
/// unrelated expressions elsewhere in the enclosing body.
fn call_scope_exprs<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> FxHashSet<ExprId<'db>> {
    let body = &ctx.bwsm.body;
    let mut visited: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut stack: Vec<HirNode<'db>> = Vec::new();

    if visited.insert(call) {
        stack.push(HirNode::Expr(call));
    }
    if let Some(&safe_call) = ctx.safe_call_inner.get(&call) {
        visited.insert(safe_call);
        if let Expr::SafeCall { receiver, .. } = body.exprs[safe_call]
            && visited.insert(receiver)
        {
            stack.push(HirNode::Expr(receiver));
        }
    }

    while let Some(node) = stack.pop() {
        if let HirNode::Expr(expr_id) = node
            && let Expr::SafeCall { receiver, .. } = body.exprs[expr_id]
            && visited.insert(receiver)
        {
            stack.push(HirNode::Expr(receiver));
        }
        each_child(body, node, |child| match child {
            HirNode::Expr(id) => {
                if visited.insert(id) {
                    stack.push(child);
                }
            }
            HirNode::Stmt(_) => {
                stack.push(child);
            }
        });
    }

    visited
}

/// A table of inference facts keyed by expression.
trait CallTable<'db> {
    type Entry;

    /// The entries of the expressions in `scope`.
    fn save(
        &self,
        scope: &FxHashSet<ExprId<'db>>,
        counter: &mut RollbackCounter,
    ) -> Vec<Self::Entry>;

    /// Put `saved` in place of every entry of the expressions in `scope`.
    fn put_back(
        &mut self,
        scope: &FxHashSet<ExprId<'db>>,
        saved: Vec<Self::Entry>,
        counter: &mut RollbackCounter,
    );
}

impl<'db, V: Clone> CallTable<'db> for ArenaMap<ExprId<'db>, V> {
    type Entry = (ExprId<'db>, V);

    fn save(
        &self,
        scope: &FxHashSet<ExprId<'db>>,
        counter: &mut RollbackCounter,
    ) -> Vec<Self::Entry> {
        scope
            .iter()
            .filter_map(|&expr| {
                let value = self.get(expr)?.clone();
                counter.tick();
                Some((expr, value))
            })
            .collect()
    }

    fn put_back(
        &mut self,
        scope: &FxHashSet<ExprId<'db>>,
        saved: Vec<Self::Entry>,
        counter: &mut RollbackCounter,
    ) {
        for &expr in scope {
            if self.remove(expr).is_some() {
                counter.tick();
            }
        }
        for (expr, value) in saved {
            counter.tick();
            self.insert(expr, value);
        }
    }
}

impl<'db, V: Clone> CallTable<'db> for FxHashMap<ExprId<'db>, V> {
    type Entry = (ExprId<'db>, V);

    fn save(
        &self,
        scope: &FxHashSet<ExprId<'db>>,
        counter: &mut RollbackCounter,
    ) -> Vec<Self::Entry> {
        scope
            .iter()
            .filter_map(|&expr| {
                let value = self.get(&expr)?.clone();
                counter.tick();
                Some((expr, value))
            })
            .collect()
    }

    fn put_back(
        &mut self,
        scope: &FxHashSet<ExprId<'db>>,
        saved: Vec<Self::Entry>,
        counter: &mut RollbackCounter,
    ) {
        for expr in scope {
            if self.remove(expr).is_some() {
                counter.tick();
            }
        }
        for (expr, value) in saved {
            counter.tick();
            self.insert(expr, value);
        }
    }
}

impl<'db> CallTable<'db> for FxHashSet<ExprId<'db>> {
    type Entry = ExprId<'db>;

    fn save(
        &self,
        scope: &FxHashSet<ExprId<'db>>,
        counter: &mut RollbackCounter,
    ) -> Vec<Self::Entry> {
        scope
            .iter()
            .filter(|expr| self.contains(*expr))
            .map(|&expr| {
                counter.tick();
                expr
            })
            .collect()
    }

    fn put_back(
        &mut self,
        scope: &FxHashSet<ExprId<'db>>,
        saved: Vec<Self::Entry>,
        counter: &mut RollbackCounter,
    ) {
        for expr in scope {
            if self.remove(expr) {
                counter.tick();
            }
        }
        for expr in saved {
            counter.tick();
            self.insert(expr);
        }
    }
}

type KotlinReferenceSite<'db> = (Option<Type<'db>>, bool, SmolStr);

/// Subtree-scoped snapshot of every inference table and flow checkpoint that a
/// speculative attempt of a Kotlin call can mutate, so a dropped attempt
/// restores the context with zero leaked state in time proportional to the
/// call's subtree rather than the whole body. The constraint storage of
/// postponed bodies has its own trial, which the caller begins and finishes.
struct SavedCallState<'db> {
    scope: FxHashSet<ExprId<'db>>,
    reported: bool,
    /// The calls outside `scope` that own a postponed argument check, which
    /// the attempt can complete and report, with whether each was reported.
    outer_checked_calls: FxHashMap<ExprId<'db>, bool>,
    deferred_lambdas_len: usize,
    refinements: RefinementCheckpoint<'db>,
    expr_tys: Vec<(ExprId<'db>, InferTy<'db>)>,
    contextual_integer_types: Vec<(ExprId<'db>, Type<'db>)>,
    dispatch_receivers: Vec<(ExprId<'db>, Type<'db>)>,
    dispatch_receiver_types: Vec<(ExprId<'db>, Type<'db>)>,
    schema_sources: Vec<(ExprId<'db>, SchemaSources<'db>)>,
    call_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    call_candidates: Vec<(ExprId<'db>, Vec<ResolvedName<'db>>)>,
    refused_call_candidates: Vec<(ExprId<'db>, Vec<ResolvedName<'db>>)>,
    reported_calls: Vec<ExprId<'db>>,
    path_resolutions: Vec<(ExprId<'db>, ResolvedName<'db>)>,
    field_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    method_ref_resolutions: Vec<(ExprId<'db>, Option<(TypeId<'db>, u32)>)>,
    constructor_resolutions: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    delegated_constructors: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    invocations: Vec<(ExprId<'db>, Invocation<'db>)>,
    assignment_targets: Vec<(ExprId<'db>, Type<'db>)>,
    raw_method_ref_qualifiers: Vec<(ExprId<'db>, bool)>,
    method_type_args: Vec<(ExprId<'db>, (TypeId<'db>, Vec<Type<'db>>))>,
    type_names: Vec<(ExprId<'db>, TypeName<'db>)>,
    self_recursive_calls: Vec<ExprId<'db>>,
    unstable_smartcasts: Vec<(ExprId<'db>, UnstableSmartcast<'db>)>,
    unstable_type_tests: Vec<(ExprId<'db>, UnstableTypeTest<'db>)>,
    pending_local_smartcasts: Vec<(ExprId<'db>, PendingLocalSmartcast<'db>)>,
    operator_resolutions: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    invoked_operators: Vec<(ExprId<'db>, (TypeId<'db>, u32))>,
    value_callees: Vec<(ExprId<'db>, (FunctionLoc<'db>, BindingId<'db>))>,
    smart_casts: Vec<ExprId<'db>>,
    smart_cast_reads: Vec<ExprId<'db>>,
    smart_cast_declared_types: Vec<(ExprId<'db>, (Type<'db>, Type<'db>))>,
    call_arg_targets: Vec<(ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>)>,
    call_contract_narrowings: Vec<(ExprId<'db>, CallContractNarrowings<'db>)>,
    captured_results: Vec<(ExprId<'db>, Type<'db>)>,
    targeted_calls: Vec<ExprId<'db>>,
    lambda_targets: Vec<(ExprId<'db>, Type<'db>)>,
    java_property_calls: Vec<ExprId<'db>>,
    open_calls: Vec<ExprId<'db>>,
    in_place_closures: Vec<ExprId<'db>>,
    unclassified_closures: Vec<ExprId<'db>>,
    in_place_lambdas: Vec<(ExprId<'db>, InvocationKind)>,
    inline_loop_lambdas: Vec<ExprId<'db>>,
    postponed_consumed_args: Vec<ExprId<'db>>,
    nested_calls: Vec<(ExprId<'db>, NestedCall<'db>)>,
    kotlin_nested_no_information: Vec<(ExprId<'db>, Vec<(usize, SmolStr)>)>,
    kotlin_callable_refs: Vec<(ExprId<'db>, CallableRefMeta)>,
    kotlin_suspended: Vec<(ExprId<'db>, FlowNodeId)>,
    kotlin_joined_lambda_results: Vec<(ExprId<'db>, Vec<Option<ExprId<'db>>>)>,
    kotlin_invocations: Vec<(ExprId<'db>, KotlinInvocationFact<'db>)>,
    intrinsic_signatures: Vec<(ExprId<'db>, Type<'db>)>,
    sam_conversions: Vec<(ExprId<'db>, (Type<'db>, Type<'db>))>,
    kotlin_reference_sites: Vec<(ExprId<'db>, KotlinReferenceSite<'db>)>,
    inferred_invocations: Vec<ExprId<'db>>,
    postponed_branch_results: Vec<ExprId<'db>>,
}

impl<'db> SavedCallState<'db> {
    /// Save the state that an attempt of `call` can change.
    fn snapshot(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) -> Self {
        let scope = call_scope_exprs(ctx, call);
        let mut counter = RollbackCounter::default();
        let reported_calls = &ctx.in_progress.reported_calls;
        let outer_checked_calls: FxHashMap<_, _> =
            ctx.postponed_assignability
                .values()
                .flatten()
                .filter_map(|check| match check.kind {
                    DeferredAssignabilityKind::Argument(owner) if !scope.contains(&owner) => {
                        Some((owner, reported_calls.contains(&owner)))
                    }
                    DeferredAssignabilityKind::Argument(_)
                    | DeferredAssignabilityKind::Assignment => None,
                })
                .collect();
        for _ in &outer_checked_calls {
            counter.tick();
        }
        let saved = Self {
            reported: reported_calls.contains(&call),
            outer_checked_calls,
            deferred_lambdas_len: ctx.deferred_lambdas.len(),
            refinements: ctx.refinements.checkpoint(),
            expr_tys: ctx.in_progress.expr_tys.save(&scope, &mut counter),
            contextual_integer_types: ctx
                .in_progress
                .contextual_integer_types
                .save(&scope, &mut counter),
            dispatch_receivers: ctx
                .in_progress
                .dispatch_receivers
                .save(&scope, &mut counter),
            dispatch_receiver_types: ctx
                .in_progress
                .dispatch_receiver_types
                .save(&scope, &mut counter),
            schema_sources: ctx.in_progress.schema_sources.save(&scope, &mut counter),
            call_resolutions: ctx.in_progress.call_resolutions.save(&scope, &mut counter),
            call_candidates: ctx.in_progress.call_candidates.save(&scope, &mut counter),
            refused_call_candidates: ctx
                .in_progress
                .refused_call_candidates
                .save(&scope, &mut counter),
            reported_calls: ctx.in_progress.reported_calls.save(&scope, &mut counter),
            path_resolutions: ctx.in_progress.path_resolutions.save(&scope, &mut counter),
            field_resolutions: ctx.in_progress.field_resolutions.save(&scope, &mut counter),
            method_ref_resolutions: ctx
                .in_progress
                .method_ref_resolutions
                .save(&scope, &mut counter),
            constructor_resolutions: ctx
                .in_progress
                .constructor_resolutions
                .save(&scope, &mut counter),
            delegated_constructors: ctx
                .in_progress
                .delegated_constructors
                .save(&scope, &mut counter),
            invocations: ctx.in_progress.invocations.save(&scope, &mut counter),
            assignment_targets: ctx
                .in_progress
                .assignment_targets
                .save(&scope, &mut counter),
            raw_method_ref_qualifiers: ctx
                .in_progress
                .raw_method_ref_qualifiers
                .save(&scope, &mut counter),
            method_type_args: ctx.in_progress.method_type_args.save(&scope, &mut counter),
            type_names: ctx.in_progress.type_names.save(&scope, &mut counter),
            self_recursive_calls: ctx
                .in_progress
                .self_recursive_calls
                .save(&scope, &mut counter),
            unstable_smartcasts: ctx
                .in_progress
                .unstable_smartcasts
                .save(&scope, &mut counter),
            unstable_type_tests: ctx
                .in_progress
                .unstable_type_tests
                .save(&scope, &mut counter),
            pending_local_smartcasts: ctx
                .in_progress
                .pending_local_smartcasts
                .save(&scope, &mut counter),
            operator_resolutions: ctx.operator_resolutions.save(&scope, &mut counter),
            invoked_operators: ctx.invoked_operators.save(&scope, &mut counter),
            value_callees: ctx.value_callees.save(&scope, &mut counter),
            smart_casts: ctx.smart_casts.save(&scope, &mut counter),
            smart_cast_reads: ctx.smart_cast_reads.save(&scope, &mut counter),
            smart_cast_declared_types: ctx.smart_cast_declared_types.save(&scope, &mut counter),
            call_arg_targets: ctx.call_arg_targets.save(&scope, &mut counter),
            call_contract_narrowings: ctx.call_contract_narrowings.save(&scope, &mut counter),
            captured_results: ctx.captured_results.save(&scope, &mut counter),
            targeted_calls: ctx.targeted_calls.save(&scope, &mut counter),
            lambda_targets: ctx.lambda_targets.save(&scope, &mut counter),
            java_property_calls: ctx.java_property_calls.save(&scope, &mut counter),
            open_calls: ctx.open_calls.save(&scope, &mut counter),
            in_place_closures: ctx.in_place_closures.save(&scope, &mut counter),
            unclassified_closures: ctx.unclassified_closures.save(&scope, &mut counter),
            in_place_lambdas: ctx.in_place_lambdas.save(&scope, &mut counter),
            inline_loop_lambdas: ctx.inline_loop_lambdas.save(&scope, &mut counter),
            postponed_consumed_args: ctx.postponed_consumed_args.save(&scope, &mut counter),
            nested_calls: ctx.nested_calls.save(&scope, &mut counter),
            kotlin_nested_no_information: ctx
                .kotlin_nested_no_information
                .save(&scope, &mut counter),
            kotlin_callable_refs: ctx.kotlin_callable_refs.save(&scope, &mut counter),
            kotlin_suspended: ctx.kotlin_suspended.save(&scope, &mut counter),
            kotlin_joined_lambda_results: ctx
                .kotlin_joined_lambda_results
                .save(&scope, &mut counter),
            kotlin_invocations: ctx.kotlin_invocations.save(&scope, &mut counter),
            intrinsic_signatures: ctx.intrinsic_signatures.save(&scope, &mut counter),
            sam_conversions: ctx.sam_conversions.save(&scope, &mut counter),
            kotlin_reference_sites: ctx.kotlin_reference_sites.save(&scope, &mut counter),
            inferred_invocations: ctx.inferred_invocations.save(&scope, &mut counter),
            postponed_branch_results: ctx.postponed_branch_results.save(&scope, &mut counter),
            scope,
        };
        counter.commit(ctx);
        saved
    }

    /// Put the saved state back, dropping what the attempt recorded.
    fn restore(self, ctx: &mut InferenceContext<'db>) {
        let mut counter = RollbackCounter::default();
        let scope = &self.scope;
        ctx.refinements.restore(self.refinements);
        ctx.deferred_lambdas.truncate(self.deferred_lambdas_len);
        for (call, was_reported) in self.outer_checked_calls {
            counter.tick();
            if was_reported {
                ctx.in_progress.reported_calls.insert(call);
            } else {
                ctx.in_progress.reported_calls.remove(&call);
            }
        }
        ctx.in_progress
            .expr_tys
            .put_back(scope, self.expr_tys, &mut counter);
        ctx.in_progress.contextual_integer_types.put_back(
            scope,
            self.contextual_integer_types,
            &mut counter,
        );
        ctx.in_progress
            .dispatch_receivers
            .put_back(scope, self.dispatch_receivers, &mut counter);
        ctx.in_progress.dispatch_receiver_types.put_back(
            scope,
            self.dispatch_receiver_types,
            &mut counter,
        );
        ctx.in_progress
            .schema_sources
            .put_back(scope, self.schema_sources, &mut counter);
        ctx.in_progress
            .call_resolutions
            .put_back(scope, self.call_resolutions, &mut counter);
        ctx.in_progress
            .call_candidates
            .put_back(scope, self.call_candidates, &mut counter);
        ctx.in_progress.refused_call_candidates.put_back(
            scope,
            self.refused_call_candidates,
            &mut counter,
        );
        ctx.in_progress
            .reported_calls
            .put_back(scope, self.reported_calls, &mut counter);
        ctx.in_progress
            .path_resolutions
            .put_back(scope, self.path_resolutions, &mut counter);
        ctx.in_progress
            .field_resolutions
            .put_back(scope, self.field_resolutions, &mut counter);
        ctx.in_progress.method_ref_resolutions.put_back(
            scope,
            self.method_ref_resolutions,
            &mut counter,
        );
        ctx.in_progress.constructor_resolutions.put_back(
            scope,
            self.constructor_resolutions,
            &mut counter,
        );
        ctx.in_progress.delegated_constructors.put_back(
            scope,
            self.delegated_constructors,
            &mut counter,
        );
        ctx.in_progress
            .invocations
            .put_back(scope, self.invocations, &mut counter);
        ctx.in_progress
            .assignment_targets
            .put_back(scope, self.assignment_targets, &mut counter);
        ctx.in_progress.raw_method_ref_qualifiers.put_back(
            scope,
            self.raw_method_ref_qualifiers,
            &mut counter,
        );
        ctx.in_progress
            .method_type_args
            .put_back(scope, self.method_type_args, &mut counter);
        ctx.in_progress
            .type_names
            .put_back(scope, self.type_names, &mut counter);
        ctx.in_progress.self_recursive_calls.put_back(
            scope,
            self.self_recursive_calls,
            &mut counter,
        );
        ctx.in_progress
            .unstable_smartcasts
            .put_back(scope, self.unstable_smartcasts, &mut counter);
        ctx.in_progress
            .unstable_type_tests
            .put_back(scope, self.unstable_type_tests, &mut counter);
        ctx.in_progress.pending_local_smartcasts.put_back(
            scope,
            self.pending_local_smartcasts,
            &mut counter,
        );
        ctx.operator_resolutions
            .put_back(scope, self.operator_resolutions, &mut counter);
        ctx.invoked_operators
            .put_back(scope, self.invoked_operators, &mut counter);
        ctx.value_callees
            .put_back(scope, self.value_callees, &mut counter);
        ctx.smart_casts
            .put_back(scope, self.smart_casts, &mut counter);
        ctx.smart_cast_reads
            .put_back(scope, self.smart_cast_reads, &mut counter);
        ctx.smart_cast_declared_types
            .put_back(scope, self.smart_cast_declared_types, &mut counter);
        ctx.call_arg_targets
            .put_back(scope, self.call_arg_targets, &mut counter);
        ctx.call_contract_narrowings
            .put_back(scope, self.call_contract_narrowings, &mut counter);
        ctx.captured_results
            .put_back(scope, self.captured_results, &mut counter);
        ctx.targeted_calls
            .put_back(scope, self.targeted_calls, &mut counter);
        ctx.lambda_targets
            .put_back(scope, self.lambda_targets, &mut counter);
        ctx.java_property_calls
            .put_back(scope, self.java_property_calls, &mut counter);
        ctx.open_calls
            .put_back(scope, self.open_calls, &mut counter);
        ctx.in_place_closures
            .put_back(scope, self.in_place_closures, &mut counter);
        ctx.unclassified_closures
            .put_back(scope, self.unclassified_closures, &mut counter);
        ctx.in_place_lambdas
            .put_back(scope, self.in_place_lambdas, &mut counter);
        ctx.inline_loop_lambdas
            .put_back(scope, self.inline_loop_lambdas, &mut counter);
        ctx.postponed_consumed_args
            .put_back(scope, self.postponed_consumed_args, &mut counter);
        ctx.nested_calls
            .put_back(scope, self.nested_calls, &mut counter);
        ctx.kotlin_nested_no_information.put_back(
            scope,
            self.kotlin_nested_no_information,
            &mut counter,
        );
        ctx.kotlin_callable_refs
            .put_back(scope, self.kotlin_callable_refs, &mut counter);
        ctx.kotlin_suspended
            .put_back(scope, self.kotlin_suspended, &mut counter);
        ctx.kotlin_joined_lambda_results.put_back(
            scope,
            self.kotlin_joined_lambda_results,
            &mut counter,
        );
        ctx.kotlin_invocations
            .put_back(scope, self.kotlin_invocations, &mut counter);
        ctx.intrinsic_signatures
            .put_back(scope, self.intrinsic_signatures, &mut counter);
        ctx.sam_conversions
            .put_back(scope, self.sam_conversions, &mut counter);
        ctx.kotlin_reference_sites
            .put_back(scope, self.kotlin_reference_sites, &mut counter);
        ctx.inferred_invocations
            .put_back(scope, self.inferred_invocations, &mut counter);
        ctx.postponed_branch_results
            .put_back(scope, self.postponed_branch_results, &mut counter);
        counter.commit(ctx);
    }
}

/// Run a speculative call attribution. An accepted attempt retains the
/// attributed facts and dependencies while discarding its provisional
/// diagnostics. A rejected one restores the call's previous state, including
/// postponed constraints, flow facts, and implicit-return dependencies.
/// The caller supplies the semantic condition for retaining the attempt.
pub fn try_call_attribution<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    attempt: impl FnOnce(&mut InferenceContext<'db>) -> bool,
) -> bool {
    let before = ctx.in_progress.diagnostics.len();
    let saved = SavedCallState::snapshot(ctx, call);
    clear_call_state(ctx, call);
    ctx.pcla.begin_trial();
    let accepted = ctx
        .typed_if_chosen(|ctx| attempt(ctx).then_some(()))
        .is_some();
    ctx.in_progress.diagnostics.truncate(before);
    vlie_inference_context::pcla::finish_trial(ctx, accepted);
    if accepted {
        // A discarded speculative diagnostic cannot suppress the diagnostic
        // that is emitted during the eventual non-speculative attribution.
        if saved.reported {
            ctx.in_progress.reported_calls.insert(call);
        } else {
            ctx.in_progress.reported_calls.remove(&call);
        }
    } else {
        saved.restore(ctx);
    }
    accepted
}

/// Drop what an earlier attribution of `call` itself recorded, so that the
/// next one starts anew. What its arguments recorded stays.
pub fn clear_call_state<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    ctx.in_progress.expr_tys.remove(call);
    ctx.in_progress.reported_calls.remove(&call);
    ctx.in_progress.call_candidates.remove(&call);
    ctx.in_progress.refused_call_candidates.remove(&call);
    ctx.in_progress.call_resolutions.remove(call);
    ctx.in_progress.method_type_args.remove(&call);
    ctx.in_progress.constructor_resolutions.remove(&call);
    ctx.in_progress.delegated_constructors.remove(&call);
    ctx.in_progress.dispatch_receivers.remove(&call);
    ctx.in_progress.dispatch_receiver_types.remove(&call);
    ctx.in_progress.field_resolutions.remove(call);
    ctx.in_progress.path_resolutions.remove(call);
    ctx.in_progress.schema_sources.remove(&call);
    ctx.in_progress.self_recursive_calls.remove(&call);
    ctx.in_progress.invocations.remove(&call);
    ctx.invoked_operators.remove(&call);
    ctx.operator_resolutions.remove(&call);
    ctx.value_callees.remove(&call);
    ctx.call_arg_targets.remove(&call);
    ctx.call_contract_narrowings.remove(&call);
    ctx.captured_results.remove(&call);
    ctx.kotlin_invocations.remove(&call);
    ctx.intrinsic_signatures.remove(&call);
    ctx.inferred_invocations.remove(&call);
}
