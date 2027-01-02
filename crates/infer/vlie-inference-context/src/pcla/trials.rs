// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The undo record of a speculative call attribution: what the body's
//! constraint storage and the context's postponed state held before it.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{ExprId, ScopeIdx};
use vlie_inference_constraints::{InferenceSession, PendingCheckpoint};
use vlie_type_model::{InferVarId, Type};

use super::Pcla;
use crate::context::{DeferredAssignability, InferenceContext, LambdaReceiver};

/// The changes made during a speculative call attribution. Pending bounds
/// are append-only; maps retain just the old values of touched entries.
pub(super) struct BodyTrial<'db> {
    pending: PendingCheckpoint,
    pub(super) completed: FxHashMap<InferVarId, Option<Type<'db>>>,
    pub(super) committed: FxHashSet<ExprId<'db>>,
    consumed: FxHashSet<ExprId<'db>>,
    receivers: FxHashMap<ScopeIdx<'db>, Option<LambdaReceiver<'db>>>,
    checks: FxHashMap<InferVarId, Option<Vec<DeferredAssignability<'db>>>>,
    pub(super) inner_variables: FxHashSet<InferVarId>,
    namespace_count: usize,
    next_expression: u32,
}

impl<'db> Pcla<'db> {
    /// Begin a speculative attribution without cloning the body's storage.
    pub fn begin_trial(&mut self) {
        self.trials.push(BodyTrial {
            pending: self.session.pending_checkpoint(),
            completed: FxHashMap::default(),
            committed: FxHashSet::default(),
            consumed: FxHashSet::default(),
            receivers: FxHashMap::default(),
            checks: FxHashMap::default(),
            inner_variables: FxHashSet::default(),
            namespace_count: self.namespaces.len(),
            next_expression: self.next_expression,
        });
    }

    /// Finish the trial, restoring only changed state if it was rejected.
    fn finish_trial(
        &mut self,
        accepted: bool,
        scopes: &mut FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
        consumed: &mut FxHashSet<ExprId<'db>>,
        checks: &mut FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
    ) {
        let Some(trial) = self.trials.pop() else {
            return;
        };
        if accepted {
            return;
        }
        self.session.restore_pending(trial.pending);
        self.namespaces.truncate(trial.namespace_count);
        self.next_expression = trial.next_expression;
        for id in trial.inner_variables {
            self.inner_variables.remove(&id);
        }
        restore_entries(&mut self.completed, trial.completed);
        restore_entries(scopes, trial.receivers);
        restore_entries(checks, trial.checks);
        for call in trial.committed {
            self.committed_calls.remove(&call);
        }
        for expr in trial.consumed {
            consumed.remove(&expr);
        }
    }

    /// Mark a consuming expression and remember a new insertion in trials.
    fn consume(&mut self, consumed: &mut FxHashSet<ExprId<'db>>, expr: ExprId<'db>) {
        if consumed.insert(expr) {
            for trial in &mut self.trials {
                trial.consumed.insert(expr);
            }
        }
    }

    /// Save the deferred checks of a variable before changing them.
    fn before_check_change(
        &mut self,
        checks: &FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
        id: InferVarId,
    ) {
        for trial in &mut self.trials {
            trial
                .checks
                .entry(id)
                .or_insert_with(|| checks.get(&id).cloned());
        }
    }

    /// Save the prior receiver binding before a speculative update.
    fn before_receiver_change(&mut self, scope: ScopeIdx<'db>, old: Option<LambdaReceiver<'db>>) {
        for trial in &mut self.trials {
            trial.receivers.entry(scope).or_insert(old);
        }
    }
}

fn restore_entries<K: std::hash::Hash + Eq, V>(
    map: &mut FxHashMap<K, V>,
    saved: FxHashMap<K, Option<V>>,
) {
    for (key, old) in saved {
        if let Some(value) = old {
            map.insert(key, value);
        } else {
            map.remove(&key);
        }
    }
}

/// Finish a speculative body attribution and undo its effects on rejection.
pub fn finish_trial(ctx: &mut InferenceContext<'_>, accepted: bool) {
    ctx.pcla.finish_trial(
        accepted,
        &mut ctx.lambda_receiver_scopes,
        &mut ctx.postponed_consumed_args,
        &mut ctx.postponed_assignability,
    );
}

/// Record that the expression contributes constraints to the body.
pub fn consume<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    ctx.pcla.consume(&mut ctx.postponed_consumed_args, expr);
}

/// File a deferred statement check under its postponed variable.
pub fn defer_check<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
    check: DeferredAssignability<'db>,
) {
    ctx.pcla
        .before_check_change(&ctx.postponed_assignability, id);
    ctx.postponed_assignability
        .entry(id)
        .or_default()
        .push(check);
}

/// Take the deferred checks for a completed variable.
pub fn take_checks<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
) -> Option<Vec<DeferredAssignability<'db>>> {
    if ctx.postponed_assignability.contains_key(&id) {
        ctx.pcla
            .before_check_change(&ctx.postponed_assignability, id);
    }
    ctx.postponed_assignability.remove(&id)
}

/// Remove duplicate entries for statements already checked.
pub fn remove_checked<'db>(ctx: &mut InferenceContext<'db>, checked: &FxHashSet<ExprId<'db>>) {
    let affected: Vec<_> = ctx
        .postponed_assignability
        .iter()
        .filter_map(|(&id, checks)| {
            checks
                .iter()
                .any(|check| checked.contains(&check.expr))
                .then_some(id)
        })
        .collect();
    for id in affected {
        ctx.pcla
            .before_check_change(&ctx.postponed_assignability, id);
        if let Some(checks) = ctx.postponed_assignability.get_mut(&id) {
            checks.retain(|check| !checked.contains(&check.expr));
            if checks.is_empty() {
                ctx.postponed_assignability.remove(&id);
            }
        }
    }
}

/// Insert or replace the receiver of a lambda's implicit scope.
pub fn bind_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    receiver: LambdaReceiver<'db>,
) {
    let old = ctx.lambda_receiver_scopes.insert(scope, receiver);
    ctx.pcla.before_receiver_change(scope, old);
}

/// Update implicit receivers whose type mentions a newly fixed variable.
pub fn fix_implicit_receivers<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
    fixed: Type<'db>,
) {
    let db = ctx.db;
    for (&scope, receiver) in &mut ctx.lambda_receiver_scopes {
        let ty = crate::utils::replace_infer_vars(db, receiver.ty, &|other, ty| {
            if other == id {
                InferenceSession::occurrence(db, ty, fixed)
            } else {
                ty
            }
        });
        if ty != receiver.ty {
            ctx.pcla.before_receiver_change(scope, Some(*receiver));
            receiver.ty = ty;
        }
    }
}
