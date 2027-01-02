// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Interprocedural method, constructor, `for-each`, and method-reference
//! dispatch for Java `this`-escape analysis (`J24011`).

use std::sync::Arc;

use vlie_hir_queries::{DefKind, Expr, ExprId, ForEachOp, Pat};
use vlie_salsa::TypeId;
use vlie_type_model::TypeKind;

use super::refs::{RefSet, RefVal, push_unique, same_slice_set};
use super::resolve::expr_class_type;
use super::state::{
    ActiveCall, BodyEntry, DeferredState, InScopeCallee, ReturnMode, Scope, Step, Warning,
};
use super::{StackFrame, WarningOrigin};

/// Evaluated call-site arguments and receiver references passed to dispatch.
pub(super) struct Invocation<'a, 'db> {
    pub(super) site: Option<rowan::TextRange>,
    pub(super) args: &'a [ExprId<'db>],
    pub(super) arg_refs: &'a [Vec<RefVal<'db>>],
    pub(super) receiver_refs: Vec<RefVal<'db>>,
    pub(super) return_mode: ReturnMode,
}

impl<'a, 'db> Scope<'a, 'db> {
    pub(super) fn finish_for_each(&mut self, id: ExprId<'db>, source: ExprId<'db>, op: ForEachOp) {
        let (src_refs, is_array, elem_ty, resolved, site) = {
            let Some(frame) = self.frames.last_mut() else {
                return;
            };
            let src_refs = frame.pop_val();
            let is_array = matches!(
                frame
                    .inference
                    .expr_types
                    .get(source)
                    .map(|t| t.kind(self.db)),
                Some(TypeKind::Array { .. })
            );
            let elem_ty = expr_class_type(self.db, &frame.inference, id);
            let resolved = frame.inference.call_resolutions.get(id).map(|d| d.kind);
            // The synthesized iterator receiver has no source of its own.
            // Every enhanced-for operation reports at the written iterable.
            let range = frame.bwsm.source_map.expr_diagnostic_range_at(
                &frame.bwsm.body,
                id,
                vlie_hir_queries::body_base_offset(self.db, frame.func),
            );
            let site = (!range.is_empty()).then_some(range);
            (src_refs, is_array, elem_ty, resolved, site)
        };
        if is_array {
            let out = match op {
                ForEachOp::Start => src_refs,
                ForEachOp::HasNext => Vec::new(),
                ForEachOp::Next => {
                    let mut out = Vec::new();
                    for r in src_refs {
                        if let Some(ind) = r.to_indirect(elem_ty) {
                            push_unique(&mut out, ind);
                        }
                    }
                    out
                }
            };
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(out);
            }
            return;
        }
        if src_refs.is_empty() {
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        }
        if let Some(DefKind::Function(member)) = resolved {
            let return_mode = match op {
                ForEachOp::HasNext => {
                    if let Some(frame) = self.frames.last_mut() {
                        frame.push_val(Vec::new());
                    }
                    ReturnMode::Discard
                }
                ForEachOp::Start | ForEachOp::Next => ReturnMode::PushToCaller,
            };
            self.invoke_resolved_method(
                member.owner,
                member.index,
                Invocation {
                    site,
                    args: &[],
                    arg_refs: &[],
                    receiver_refs: src_refs,
                    return_mode,
                },
            );
        } else {
            if let Some(site) = site
                && src_refs.iter().any(|r| self.triggers_unknown_leak(*r))
            {
                self.leak_at_current(site);
            }
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
        }
    }

    pub(super) fn finish_method_ref(&mut self, id: ExprId<'db>, has_receiver: bool) {
        let (recv_refs, method_name, def, class) = {
            let Some(frame) = self.frames.last_mut() else {
                return;
            };
            let recv_refs = if has_receiver {
                frame.pop_val()
            } else {
                Vec::new()
            };
            let method_name = match &frame.bwsm.body.exprs[id] {
                Expr::MethodRef { method_name, .. } => method_name.clone(),
                _ => {
                    frame.push_val(Vec::new());
                    return;
                }
            };
            let def = frame.inference.method_ref_resolution(id).map(|d| d.kind);
            (recv_refs, method_name, def, frame.class)
        };
        let site = self.expr_range(id);

        match def {
            Some(DefKind::Function(member))
                if has_receiver
                    && !recv_refs.is_empty()
                    && !self.member_is_static(member.owner, member.index) =>
            {
                self.push_deferred_frame();
                self.invoke_resolved_method(
                    member.owner,
                    member.index,
                    Invocation {
                        site,
                        args: &[],
                        arg_refs: &[],
                        receiver_refs: recv_refs,
                        return_mode: ReturnMode::PushToCaller,
                    },
                );
            }
            Some(DefKind::Constructor(member)) if !has_receiver && method_name == "new" => {
                let ctor_recv = self.implicit_outer_refs(class, member.owner);
                if ctor_recv.is_empty() {
                    if let Some(frame) = self.frames.last_mut() {
                        frame.push_val(Vec::new());
                    }
                    return;
                }
                self.push_deferred_frame();
                self.invoke_constructor(
                    member.owner,
                    Some(member.index),
                    Invocation {
                        site,
                        args: &[],
                        arg_refs: &[],
                        receiver_refs: ctor_recv,
                        return_mode: ReturnMode::PushToCaller,
                    },
                );
            }
            _ => {
                if let Some(frame) = self.frames.last_mut() {
                    frame.push_val(Vec::new());
                }
            }
        }
    }

    fn push_deferred_frame(&mut self) {
        let Some(frame) = self.frames.last_mut() else {
            return;
        };
        let state = DeferredState {
            prev_warnings: self.warnings.len(),
            prev_refs: frame.refs.clone(),
        };
        frame.refs.return_refs.clear();
        self.steps.push(Step::FinishDeferred(Box::new(state)));
    }

    pub(super) fn finish_call(&mut self, id: ExprId<'db>, has_receiver: bool, arg_count: usize) {
        let (bwsm, inference, arg_refs, explicit_recv, outer_refs, class) = {
            let Some(frame) = self.frames.last_mut() else {
                return;
            };
            let mut arg_refs = Vec::with_capacity(arg_count);
            for _ in 0..arg_count {
                arg_refs.push(frame.pop_val());
            }
            arg_refs.reverse();
            let explicit_recv = if has_receiver {
                frame.pop_val()
            } else {
                Vec::new()
            };
            let outer_refs = if matches!(
                &frame.bwsm.body.exprs[id],
                Expr::Call { outer: Some(_), .. }
            ) {
                Some(frame.pop_val())
            } else {
                None
            };
            (
                Arc::clone(&frame.bwsm),
                Arc::clone(&frame.inference),
                arg_refs,
                explicit_recv,
                outer_refs,
                frame.class,
            )
        };
        let Expr::Call {
            receiver,
            method_name,
            args,
            ..
        } = &bwsm.body.exprs[id]
        else {
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        };

        // Explicit `super(...)`: run instance field initializers and instance
        // initializer blocks without entering superclass constructor.
        if receiver.is_none() && method_name == "super" {
            let target_class = self.target_class;
            let run = self.frames.last_mut().and_then(|frame| {
                frame.push_val(Vec::new());
                if frame.is_constructor && !frame.ran_initializers {
                    frame.ran_initializers = true;
                    let suppressible = frame.suppressible(target_class);
                    // A qualified superclass invocation uses its outer
                    // expression as the receiver of initializer analysis.
                    Some((
                        outer_refs.unwrap_or_else(|| frame.refs.this_refs.clone()),
                        suppressible,
                    ))
                } else {
                    None
                }
            });
            if let Some((this_refs, suppressible)) = run {
                let site = self
                    .paren(id)
                    .or_else(|| self.expr_range(id))
                    .unwrap_or_default();
                self.enqueue_initializers_for_type(class, &this_refs, site, suppressible);
            }
            return;
        }

        // Explicit `this(...)`: follow the delegated constructor.
        if receiver.is_none() && method_name == "this" {
            let this_refs = self
                .frames
                .last_mut()
                .map(|frame| {
                    frame.push_val(Vec::new());
                    frame.refs.this_refs.clone()
                })
                .unwrap_or_default();
            if let Some(DefKind::Constructor(member)) =
                inference.constructor_resolution(id).map(|d| d.kind)
            {
                let site = self.paren(id);
                self.invoke_constructor(
                    member.owner,
                    Some(member.index),
                    Invocation {
                        site,
                        args,
                        arg_refs: &arg_refs,
                        receiver_refs: this_refs,
                        return_mode: ReturnMode::Discard,
                    },
                );
            }
            return;
        }

        let call_site = self.paren(id);
        let Some(DefKind::Function(member)) = inference.call_resolutions.get(id).map(|d| d.kind)
        else {
            // JLS 10.7: `array.clone()` is handled synthetically by inference
            // without recording a `call_resolutions` entry.
            if let Some(r) = *receiver
                && method_name == "clone"
                && args.is_empty()
                && matches!(
                    inference.expr_types.get(r).map(|t| t.kind(self.db)),
                    Some(TypeKind::Array { .. })
                )
            {
                self.invoke_unknown(call_site, args, &arg_refs, &explicit_recv);
            }
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        };

        let is_static = self.member_is_static(member.owner, member.index);
        let receiver_refs = if is_static {
            Vec::new()
        } else if receiver.is_some() {
            explicit_recv
        } else if self.is_self_or_supertype(class, member.owner) {
            self.frames
                .last()
                .map(|f| f.refs.this_refs.clone())
                .unwrap_or_default()
        } else if let Some(enclosing) = self.enclosing_class(class)
            && self.is_self_or_supertype(enclosing, member.owner)
        {
            self.frames
                .last()
                .map(|f| f.refs.peel_outer(enclosing))
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        self.invoke_resolved_method(
            member.owner,
            member.index,
            Invocation {
                site: call_site,
                args,
                arg_refs: &arg_refs,
                receiver_refs,
                return_mode: ReturnMode::PushToCaller,
            },
        );
    }

    pub(super) fn invoke_resolved_method(
        &mut self,
        owner: TypeId<'db>,
        index: u32,
        call: Invocation<'_, 'db>,
    ) {
        if self.is_object_final_method(owner, index) {
            if call.return_mode == ReturnMode::PushToCaller
                && let Some(frame) = self.frames.last_mut()
            {
                frame.push_val(Vec::new());
            }
            return;
        }

        if let Some(callee) = self.invokable_method(owner, index) {
            self.invoke_invokable(
                call.site,
                callee,
                call.arg_refs,
                call.receiver_refs,
                call.return_mode,
            );
            return;
        }

        // Concrete dynamic dispatch when a single receiver reference names an
        // in-scope class overriding `(owner, index)`.
        if !self.in_scope(owner)
            && call.receiver_refs.len() == 1
            && let Some(concrete) = call.receiver_refs[0].ty
            && let Some(callee) = self.find_target_method(concrete, owner, index)
        {
            self.invoke_invokable(
                call.site,
                callee,
                call.arg_refs,
                call.receiver_refs,
                call.return_mode,
            );
            return;
        }

        if self.frames.last().is_some() {
            self.invoke_unknown(call.site, call.args, call.arg_refs, &call.receiver_refs);
        }
        if call.return_mode == ReturnMode::PushToCaller
            && let Some(frame) = self.frames.last_mut()
        {
            frame.push_val(Vec::new());
        }
    }

    pub(super) fn invoke_constructor(
        &mut self,
        owner: TypeId<'db>,
        index: Option<u32>,
        call: Invocation<'_, 'db>,
    ) {
        if !self.in_scope(owner) {
            if self.frames.last().is_some() {
                self.invoke_unknown(call.site, call.args, call.arg_refs, &call.receiver_refs);
            }
            if call.return_mode == ReturnMode::PushToCaller
                && let Some(frame) = self.frames.last_mut()
            {
                frame.push_val(call.receiver_refs);
            }
            return;
        }
        if let Some(callee) = self.in_scope_constructor(owner, index) {
            self.invoke_invokable(
                call.site,
                callee,
                call.arg_refs,
                call.receiver_refs,
                call.return_mode,
            );
            return;
        }
        if call.return_mode == ReturnMode::PushToCaller
            && let Some(frame) = self.frames.last_mut()
        {
            frame.push_val(call.receiver_refs.clone());
        }
        if !call.receiver_refs.is_empty() {
            let suppressible = self
                .frames
                .last()
                .is_some_and(|f| f.suppressible(self.target_class));
            self.enqueue_initializers_for_type(
                owner,
                &call.receiver_refs,
                call.site.unwrap_or_default(),
                suppressible,
            );
        }
    }

    fn invoke_invokable(
        &mut self,
        site: Option<rowan::TextRange>,
        callee: InScopeCallee<'db>,
        arg_refs: &[Vec<RefVal<'db>>],
        receiver_refs: Vec<RefVal<'db>>,
        return_mode: ReturnMode,
    ) {
        let bwsm = vlie_hir_queries::function_body(self.db, callee.func);
        let mut callee_refs = RefSet::default();
        for r in receiver_refs {
            callee_refs.add_this(r);
        }
        for (pat_id, refs) in bwsm.body.params.iter().zip(arg_refs.iter()) {
            if let Pat::Bind { binding, .. } = bwsm.body.pats[*pat_id] {
                callee_refs.add_var(binding, refs.iter().copied());
            }
        }
        if callee_refs.is_empty_entry()
            || self.active.iter().any(|a| {
                a.func == callee.func
                    && same_slice_set(&a.this_refs, &callee_refs.this_refs)
                    && same_slice_set(&a.var_refs, &callee_refs.var_refs)
            })
        {
            if return_mode == ReturnMode::PushToCaller
                && let Some(frame) = self.frames.last_mut()
            {
                frame.push_val(Vec::new());
            }
            return;
        }

        self.active.push(ActiveCall {
            func: callee.func,
            this_refs: callee_refs.this_refs.clone(),
            var_refs: callee_refs.var_refs.clone(),
        });
        let pushed_call_stack = if let Some(site) = site
            && let Some(caller) = self.frames.last()
        {
            self.call_stack.push(StackFrame {
                origin: WarningOrigin::Body(caller.func),
                site,
                is_initializer: false,
                suppressible: caller.suppressible(self.target_class),
            });
            true
        } else {
            false
        };
        self.enter_body(BodyEntry {
            func: callee.func,
            class: callee.owner,
            is_constructor: callee.is_constructor,
            is_initializer: false,
            refs: callee_refs,
            pushed_call_stack,
            pushed_active: true,
            return_mode,
        });
    }

    pub(super) fn invoke_unknown(
        &mut self,
        site: Option<rowan::TextRange>,
        args: &[ExprId<'db>],
        arg_refs: &[Vec<RefVal<'db>>],
        receiver_refs: &[RefVal<'db>],
    ) {
        if let Some(site) = site
            && receiver_refs.iter().any(|r| self.triggers_unknown_leak(*r))
        {
            self.leak_at_current(site);
        }
        for (&arg, refs) in args.iter().zip(arg_refs.iter()) {
            if refs.iter().any(|r| self.triggers_unknown_leak(*r))
                && let Some(at) = self.argument(arg)
            {
                self.leak_at_current(at);
            }
        }
    }

    /// Record a leak at `site` in the active frame with the current call stack.
    pub(super) fn leak_at_current(&mut self, site: rowan::TextRange) {
        let Some(frame) = self.frames.last() else {
            return;
        };
        let mut stack = self.call_stack.clone();
        stack.push(StackFrame {
            origin: WarningOrigin::Body(frame.func),
            site,
            is_initializer: false,
            suppressible: frame.suppressible(self.target_class),
        });
        let origin = stack
            .iter()
            .find(|f| f.is_initializer)
            .map(|f| f.origin)
            .unwrap_or(stack[0].origin);
        self.warnings.push(Warning { origin, stack });
    }
}
