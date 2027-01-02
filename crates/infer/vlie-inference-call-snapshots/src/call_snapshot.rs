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
    Invocation, KotlinInvocationFact, PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast,
    UnstableTypeTest,
};
use vlie_inference_context::state::NestedCall;
use vlie_inference_flow_facts::{FlowNodeId, RefinementCheckpoint};

fn clone_unstable_smartcast<'db>(cast: &UnstableSmartcast<'db>) -> UnstableSmartcast<'db> {
    UnstableSmartcast {
        declared: cast.declared,
        report: cast.report.clone(),
    }
}

fn clone_pending_local_smartcast<'db>(
    pending: &PendingLocalSmartcast<'db>,
) -> PendingLocalSmartcast<'db> {
    PendingLocalSmartcast {
        read_expr: pending.read_expr,
        owner: pending.owner,
        binding: pending.binding,
        read: pending.read,
        kind: pending.kind,
        declared: pending.declared,
        narrowed: pending.narrowed,
        recorded_smart_cast: pending.recorded_smart_cast,
        suppress_diagnostic: pending.suppress_diagnostic,
    }
}

fn clone_unstable_type_test<'db>(test: &UnstableTypeTest<'db>) -> UnstableTypeTest<'db> {
    UnstableTypeTest {
        narrowed: test.narrowed,
        demands: test
            .demands
            .iter()
            .map(|demand| match demand {
                SmartcastDemand::Member(cast) => {
                    SmartcastDemand::Member(clone_unstable_smartcast(cast))
                }
                SmartcastDemand::Local(local) => {
                    SmartcastDemand::Local(clone_pending_local_smartcast(local))
                }
            })
            .collect(),
    }
}

fn clone_call_contract_narrowings<'db>(
    narrowings: &CallContractNarrowings<'db>,
) -> CallContractNarrowings<'db> {
    CallContractNarrowings {
        on_true: narrowings.on_true.clone(),
        on_false: narrowings.on_false.clone(),
        on_null: narrowings.on_null.clone(),
        on_not_null: narrowings.on_not_null.clone(),
    }
}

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
fn call_scope_exprs<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
) -> (Vec<ExprId<'db>>, FxHashSet<ExprId<'db>>) {
    let body = &ctx.bwsm.body;
    let mut visited: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut exprs: Vec<ExprId<'db>> = Vec::new();
    let mut stack: Vec<HirNode<'db>> = Vec::new();

    if visited.insert(call) {
        exprs.push(call);
        stack.push(HirNode::Expr(call));
    }
    if let Some(&safe_call) = ctx.safe_call_inner.get(&call) {
        if visited.insert(safe_call) {
            exprs.push(safe_call);
        }
        if let Expr::SafeCall { receiver, .. } = body.exprs[safe_call]
            && visited.insert(receiver)
        {
            exprs.push(receiver);
            stack.push(HirNode::Expr(receiver));
        }
    }

    while let Some(node) = stack.pop() {
        if let HirNode::Expr(expr_id) = node
            && let Expr::SafeCall { receiver, .. } = body.exprs[expr_id]
            && visited.insert(receiver)
        {
            exprs.push(receiver);
            stack.push(HirNode::Expr(receiver));
        }
        each_child(body, node, |child| match child {
            HirNode::Expr(id) => {
                if visited.insert(id) {
                    exprs.push(id);
                    stack.push(child);
                }
            }
            HirNode::Stmt(_) => {
                stack.push(child);
            }
        });
    }

    (exprs, visited)
}

fn snapshot_arena<'db, V: Clone>(
    map: &ArenaMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(expr) {
            counter.tick();
            saved.push((expr, value.clone()));
        }
    }
    saved
}

fn restore_arena<'db, V>(
    map: &mut ArenaMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    saved: Vec<(ExprId<'db>, V)>,
    counter: &mut RollbackCounter,
) {
    for &expr in scope {
        if map.get(expr).is_some() {
            map.remove(expr);
            counter.tick();
        }
    }
    for (expr, value) in saved {
        counter.tick();
        map.insert(expr, value);
    }
}

fn snapshot_map<'db, V: Clone>(
    map: &FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    if map.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(&expr) {
            counter.tick();
            saved.push((expr, value.clone()));
        }
    }
    saved
}

fn snapshot_map_with<'db, V>(
    map: &FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    clone: impl Fn(&V) -> V,
    counter: &mut RollbackCounter,
) -> Vec<(ExprId<'db>, V)> {
    if map.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if let Some(value) = map.get(&expr) {
            counter.tick();
            saved.push((expr, clone(value)));
        }
    }
    saved
}

fn restore_map<'db, V>(
    map: &mut FxHashMap<ExprId<'db>, V>,
    scope: &[ExprId<'db>],
    saved: Vec<(ExprId<'db>, V)>,
    counter: &mut RollbackCounter,
) {
    if !map.is_empty() {
        for &expr in scope {
            if map.remove(&expr).is_some() {
                counter.tick();
            }
        }
    }
    for (expr, value) in saved {
        counter.tick();
        map.insert(expr, value);
    }
}

fn snapshot_set<'db>(
    set: &FxHashSet<ExprId<'db>>,
    scope: &[ExprId<'db>],
    counter: &mut RollbackCounter,
) -> Vec<ExprId<'db>> {
    if set.is_empty() {
        return Vec::new();
    }
    let mut saved = Vec::new();
    for &expr in scope {
        if set.contains(&expr) {
            counter.tick();
            saved.push(expr);
        }
    }
    saved
}

fn restore_set<'db>(
    set: &mut FxHashSet<ExprId<'db>>,
    scope: &[ExprId<'db>],
    saved: Vec<ExprId<'db>>,
    counter: &mut RollbackCounter,
) {
    if !set.is_empty() {
        for &expr in scope {
            if set.remove(&expr) {
                counter.tick();
            }
        }
    }
    for expr in saved {
        counter.tick();
        set.insert(expr);
    }
}

type KotlinReferenceSite<'db> = (Option<Type<'db>>, bool, SmolStr);

/// Subtree-scoped snapshot of every inference table and flow checkpoint that a
/// speculative call attribution can mutate, so a dropped attempt
/// restores the context with zero leaked state in time proportional to the
/// call's subtree rather than the whole body.
struct SavedCallState<'db> {
    scope: Vec<ExprId<'db>>,
    reported: bool,
    reported_extra: Vec<(ExprId<'db>, bool)>,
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
    super_calls_omitting_arguments: Vec<ExprId<'db>>,
    path_resolutions: Vec<(ExprId<'db>, ResolvedName<'db>)>,
    implicit_it_reads: Vec<ExprId<'db>>,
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
    postponed_branch_results: Vec<ExprId<'db>>,
    inferred_invocations: Vec<ExprId<'db>>,
}

impl<'db> SavedCallState<'db> {
    fn snapshot(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) -> Self {
        let (scope, scope_set) = call_scope_exprs(ctx, call);
        let mut counter = RollbackCounter::default();
        let mut reported_extra = Vec::new();
        if !ctx.postponed_assignability.is_empty() {
            let mut seen_extra = FxHashSet::default();
            for checks in ctx.postponed_assignability.values() {
                for check in checks {
                    if let DeferredAssignabilityKind::Argument(other) = check.kind
                        && !scope_set.contains(&other)
                        && seen_extra.insert(other)
                    {
                        counter.tick();
                        reported_extra
                            .push((other, ctx.in_progress.reported_calls.contains(&other)));
                    }
                }
            }
        }
        let saved = Self {
            reported: ctx.in_progress.reported_calls.contains(&call),
            reported_extra,
            deferred_lambdas_len: ctx.deferred_lambdas.len(),
            refinements: ctx.refinements.checkpoint(),
            expr_tys: snapshot_arena(&ctx.in_progress.expr_tys, &scope, &mut counter),
            contextual_integer_types: snapshot_map(
                &ctx.in_progress.contextual_integer_types,
                &scope,
                &mut counter,
            ),
            dispatch_receivers: snapshot_map(
                &ctx.in_progress.dispatch_receivers,
                &scope,
                &mut counter,
            ),
            dispatch_receiver_types: snapshot_map(
                &ctx.in_progress.dispatch_receiver_types,
                &scope,
                &mut counter,
            ),
            schema_sources: snapshot_map(&ctx.in_progress.schema_sources, &scope, &mut counter),
            call_resolutions: snapshot_arena(
                &ctx.in_progress.call_resolutions,
                &scope,
                &mut counter,
            ),
            call_candidates: snapshot_map(&ctx.in_progress.call_candidates, &scope, &mut counter),
            refused_call_candidates: snapshot_map(
                &ctx.in_progress.refused_call_candidates,
                &scope,
                &mut counter,
            ),
            reported_calls: snapshot_set(&ctx.in_progress.reported_calls, &scope, &mut counter),
            super_calls_omitting_arguments: snapshot_set(
                &ctx.in_progress.super_calls_omitting_arguments,
                &scope,
                &mut counter,
            ),
            path_resolutions: snapshot_arena(
                &ctx.in_progress.path_resolutions,
                &scope,
                &mut counter,
            ),
            implicit_it_reads: snapshot_set(
                &ctx.in_progress.implicit_it_reads,
                &scope,
                &mut counter,
            ),
            field_resolutions: snapshot_arena(
                &ctx.in_progress.field_resolutions,
                &scope,
                &mut counter,
            ),
            method_ref_resolutions: snapshot_arena(
                &ctx.in_progress.method_ref_resolutions,
                &scope,
                &mut counter,
            ),
            constructor_resolutions: snapshot_map(
                &ctx.in_progress.constructor_resolutions,
                &scope,
                &mut counter,
            ),
            delegated_constructors: snapshot_map(
                &ctx.in_progress.delegated_constructors,
                &scope,
                &mut counter,
            ),
            invocations: snapshot_map(&ctx.in_progress.invocations, &scope, &mut counter),
            assignment_targets: snapshot_map(
                &ctx.in_progress.assignment_targets,
                &scope,
                &mut counter,
            ),
            raw_method_ref_qualifiers: snapshot_map(
                &ctx.in_progress.raw_method_ref_qualifiers,
                &scope,
                &mut counter,
            ),
            method_type_args: snapshot_map(&ctx.in_progress.method_type_args, &scope, &mut counter),
            type_names: snapshot_map(&ctx.in_progress.type_names, &scope, &mut counter),
            self_recursive_calls: snapshot_set(
                &ctx.in_progress.self_recursive_calls,
                &scope,
                &mut counter,
            ),
            unstable_smartcasts: snapshot_map_with(
                &ctx.in_progress.unstable_smartcasts,
                &scope,
                clone_unstable_smartcast,
                &mut counter,
            ),
            unstable_type_tests: snapshot_map_with(
                &ctx.in_progress.unstable_type_tests,
                &scope,
                clone_unstable_type_test,
                &mut counter,
            ),
            pending_local_smartcasts: snapshot_map_with(
                &ctx.in_progress.pending_local_smartcasts,
                &scope,
                clone_pending_local_smartcast,
                &mut counter,
            ),
            operator_resolutions: snapshot_map(&ctx.operator_resolutions, &scope, &mut counter),
            invoked_operators: snapshot_map(&ctx.invoked_operators, &scope, &mut counter),
            value_callees: snapshot_map(&ctx.value_callees, &scope, &mut counter),
            smart_casts: snapshot_set(&ctx.smart_casts, &scope, &mut counter),
            smart_cast_reads: snapshot_set(&ctx.smart_cast_reads, &scope, &mut counter),
            smart_cast_declared_types: snapshot_map(
                &ctx.smart_cast_declared_types,
                &scope,
                &mut counter,
            ),
            call_arg_targets: snapshot_map(&ctx.call_arg_targets, &scope, &mut counter),
            call_contract_narrowings: snapshot_map_with(
                &ctx.call_contract_narrowings,
                &scope,
                clone_call_contract_narrowings,
                &mut counter,
            ),
            captured_results: snapshot_map(&ctx.captured_results, &scope, &mut counter),
            targeted_calls: snapshot_set(&ctx.targeted_calls, &scope, &mut counter),
            lambda_targets: snapshot_map(&ctx.lambda_targets, &scope, &mut counter),
            java_property_calls: snapshot_set(&ctx.java_property_calls, &scope, &mut counter),
            open_calls: snapshot_set(&ctx.open_calls, &scope, &mut counter),
            in_place_closures: snapshot_set(&ctx.in_place_closures, &scope, &mut counter),
            unclassified_closures: snapshot_set(&ctx.unclassified_closures, &scope, &mut counter),
            in_place_lambdas: snapshot_map(&ctx.in_place_lambdas, &scope, &mut counter),
            inline_loop_lambdas: snapshot_set(&ctx.inline_loop_lambdas, &scope, &mut counter),
            postponed_consumed_args: snapshot_set(
                &ctx.postponed_consumed_args,
                &scope,
                &mut counter,
            ),
            nested_calls: snapshot_map(&ctx.nested_calls, &scope, &mut counter),
            kotlin_nested_no_information: snapshot_map(
                &ctx.kotlin_nested_no_information,
                &scope,
                &mut counter,
            ),
            kotlin_callable_refs: snapshot_map(&ctx.kotlin_callable_refs, &scope, &mut counter),
            kotlin_suspended: snapshot_map(&ctx.kotlin_suspended, &scope, &mut counter),
            kotlin_joined_lambda_results: snapshot_map(
                &ctx.kotlin_joined_lambda_results,
                &scope,
                &mut counter,
            ),
            kotlin_invocations: snapshot_map(&ctx.kotlin_invocations, &scope, &mut counter),
            intrinsic_signatures: snapshot_map(&ctx.intrinsic_signatures, &scope, &mut counter),
            sam_conversions: snapshot_map(&ctx.sam_conversions, &scope, &mut counter),
            kotlin_reference_sites: snapshot_map(&ctx.kotlin_reference_sites, &scope, &mut counter),
            postponed_branch_results: snapshot_set(
                &ctx.postponed_branch_results,
                &scope,
                &mut counter,
            ),
            inferred_invocations: snapshot_set(&ctx.inferred_invocations, &scope, &mut counter),
            scope,
        };
        counter.commit(ctx);
        saved
    }

    fn restore(self, ctx: &mut InferenceContext<'db>) {
        let mut counter = RollbackCounter::default();
        let scope = &self.scope;
        ctx.refinements.restore(self.refinements);
        ctx.deferred_lambdas.truncate(self.deferred_lambdas_len);
        restore_arena(
            &mut ctx.in_progress.expr_tys,
            scope,
            self.expr_tys,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.contextual_integer_types,
            scope,
            self.contextual_integer_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.dispatch_receivers,
            scope,
            self.dispatch_receivers,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.dispatch_receiver_types,
            scope,
            self.dispatch_receiver_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.schema_sources,
            scope,
            self.schema_sources,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.call_resolutions,
            scope,
            self.call_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.call_candidates,
            scope,
            self.call_candidates,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.refused_call_candidates,
            scope,
            self.refused_call_candidates,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.reported_calls,
            scope,
            self.reported_calls,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.super_calls_omitting_arguments,
            scope,
            self.super_calls_omitting_arguments,
            &mut counter,
        );
        for (other, was_reported) in self.reported_extra {
            if was_reported {
                if ctx.in_progress.reported_calls.insert(other) {
                    counter.tick();
                }
            } else if ctx.in_progress.reported_calls.remove(&other) {
                counter.tick();
            }
        }
        restore_arena(
            &mut ctx.in_progress.path_resolutions,
            scope,
            self.path_resolutions,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.implicit_it_reads,
            scope,
            self.implicit_it_reads,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.field_resolutions,
            scope,
            self.field_resolutions,
            &mut counter,
        );
        restore_arena(
            &mut ctx.in_progress.method_ref_resolutions,
            scope,
            self.method_ref_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.constructor_resolutions,
            scope,
            self.constructor_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.delegated_constructors,
            scope,
            self.delegated_constructors,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.invocations,
            scope,
            self.invocations,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.assignment_targets,
            scope,
            self.assignment_targets,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.raw_method_ref_qualifiers,
            scope,
            self.raw_method_ref_qualifiers,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.method_type_args,
            scope,
            self.method_type_args,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.type_names,
            scope,
            self.type_names,
            &mut counter,
        );
        restore_set(
            &mut ctx.in_progress.self_recursive_calls,
            scope,
            self.self_recursive_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.unstable_smartcasts,
            scope,
            self.unstable_smartcasts,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.unstable_type_tests,
            scope,
            self.unstable_type_tests,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_progress.pending_local_smartcasts,
            scope,
            self.pending_local_smartcasts,
            &mut counter,
        );
        restore_map(
            &mut ctx.operator_resolutions,
            scope,
            self.operator_resolutions,
            &mut counter,
        );
        restore_map(
            &mut ctx.invoked_operators,
            scope,
            self.invoked_operators,
            &mut counter,
        );
        restore_map(
            &mut ctx.value_callees,
            scope,
            self.value_callees,
            &mut counter,
        );
        restore_set(&mut ctx.smart_casts, scope, self.smart_casts, &mut counter);
        restore_set(
            &mut ctx.smart_cast_reads,
            scope,
            self.smart_cast_reads,
            &mut counter,
        );
        restore_map(
            &mut ctx.smart_cast_declared_types,
            scope,
            self.smart_cast_declared_types,
            &mut counter,
        );
        restore_map(
            &mut ctx.call_arg_targets,
            scope,
            self.call_arg_targets,
            &mut counter,
        );
        restore_map(
            &mut ctx.call_contract_narrowings,
            scope,
            self.call_contract_narrowings,
            &mut counter,
        );
        restore_map(
            &mut ctx.captured_results,
            scope,
            self.captured_results,
            &mut counter,
        );
        restore_set(
            &mut ctx.targeted_calls,
            scope,
            self.targeted_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.lambda_targets,
            scope,
            self.lambda_targets,
            &mut counter,
        );
        restore_set(
            &mut ctx.java_property_calls,
            scope,
            self.java_property_calls,
            &mut counter,
        );
        restore_set(&mut ctx.open_calls, scope, self.open_calls, &mut counter);
        restore_set(
            &mut ctx.in_place_closures,
            scope,
            self.in_place_closures,
            &mut counter,
        );
        restore_set(
            &mut ctx.unclassified_closures,
            scope,
            self.unclassified_closures,
            &mut counter,
        );
        restore_map(
            &mut ctx.in_place_lambdas,
            scope,
            self.in_place_lambdas,
            &mut counter,
        );
        restore_set(
            &mut ctx.inline_loop_lambdas,
            scope,
            self.inline_loop_lambdas,
            &mut counter,
        );
        restore_set(
            &mut ctx.postponed_consumed_args,
            scope,
            self.postponed_consumed_args,
            &mut counter,
        );
        restore_map(
            &mut ctx.nested_calls,
            scope,
            self.nested_calls,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_nested_no_information,
            scope,
            self.kotlin_nested_no_information,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_callable_refs,
            scope,
            self.kotlin_callable_refs,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_suspended,
            scope,
            self.kotlin_suspended,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_joined_lambda_results,
            scope,
            self.kotlin_joined_lambda_results,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_invocations,
            scope,
            self.kotlin_invocations,
            &mut counter,
        );
        restore_map(
            &mut ctx.intrinsic_signatures,
            scope,
            self.intrinsic_signatures,
            &mut counter,
        );
        restore_map(
            &mut ctx.sam_conversions,
            scope,
            self.sam_conversions,
            &mut counter,
        );
        restore_map(
            &mut ctx.kotlin_reference_sites,
            scope,
            self.kotlin_reference_sites,
            &mut counter,
        );
        restore_set(
            &mut ctx.postponed_branch_results,
            scope,
            self.postponed_branch_results,
            &mut counter,
        );
        restore_set(
            &mut ctx.inferred_invocations,
            scope,
            self.inferred_invocations,
            &mut counter,
        );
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

pub fn clear_call_state<'db>(ctx: &mut InferenceContext<'db>, call: ExprId<'db>) {
    ctx.in_progress.expr_tys.remove(call);
    ctx.in_progress.reported_calls.remove(&call);
    ctx.in_progress.super_calls_omitting_arguments.remove(&call);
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
