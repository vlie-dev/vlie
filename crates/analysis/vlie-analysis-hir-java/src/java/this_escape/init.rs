// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Instance initializer scheduling, frame exit, and class creation handling
//! for Java `this`-escape analysis (`J24011`).

use std::sync::Arc;

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{DefKind, Expr, ExprId, FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_item_tree::{MemberItem, Modifiers};
use vlie_salsa::{DeclOrigin, TypeId};

use super::invoke::Invocation;
use super::refs::{RefSet, RefVal, extend_unique, push_unique};
use super::resolve::{expr_class_type, has_static_modifier};
use super::state::{BodyEntry, InitializerTask, ReturnMode, Scope, Step};
use super::{StackFrame, WarningOrigin, class_at};

/// Evaluated inputs popped for a `new` or anonymous class creation step.
struct CreationInputs<'db> {
    bwsm: Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
    inference: Arc<vlie_hir_queries::InferenceResult<'db>>,
    arg_refs: Vec<Vec<RefVal<'db>>>,
    outer_refs: Vec<RefVal<'db>>,
    class: TypeId<'db>,
}

impl<'a, 'db> Scope<'a, 'db> {
    pub(super) fn enqueue_initializers_for_type(
        &mut self,
        class: TypeId<'db>,
        this_refs: &[RefVal<'db>],
        super_site: rowan::TextRange,
        suppressible: bool,
    ) {
        if this_refs.is_empty() {
            return;
        }
        match class.origin(self.db) {
            DeclOrigin::Source(_) => {
                if let Some(loc) = self.class_loc(class) {
                    self.enqueue_source_initializers(
                        class,
                        &loc,
                        this_refs,
                        super_site,
                        suppressible,
                    );
                }
            }
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
                self.enqueue_inner_initializers(class, this_refs, super_site, suppressible);
            }
            _ => {}
        }
    }

    pub(super) fn enqueue_source_initializers(
        &mut self,
        class_id: TypeId<'db>,
        loc: &ItemLoc,
        this_refs: &[RefVal<'db>],
        super_site: rowan::TextRange,
        suppressible: bool,
    ) {
        let Some(class) = class_at(self.tree, loc) else {
            return;
        };
        let mut init_funcs = Vec::new();
        for (index, member) in class.members.iter().enumerate() {
            let is_instance_init = match member {
                MemberItem::Field(field) => !field.modifiers.contains(Modifiers::STATIC),
                MemberItem::Initializer(init) => !init.is_static,
                _ => false,
            };
            if is_instance_init {
                init_funcs.push(FunctionLoc::of_member(
                    self.db,
                    self.file_id,
                    loc.clone(),
                    index as u32,
                ));
            }
        }
        // Push in reverse so initializers execute in declaration order.
        for init_func in init_funcs.into_iter().rev() {
            self.steps
                .push(Step::RunInitializer(Box::new(InitializerTask {
                    init_func,
                    class_id,
                    this_refs: this_refs.to_vec(),
                    super_site,
                    suppressible,
                })));
        }
    }

    pub(super) fn enqueue_inner_initializers(
        &mut self,
        class_id: TypeId<'db>,
        this_refs: &[RefVal<'db>],
        super_site: rowan::TextRange,
        suppressible: bool,
    ) {
        let Some((creator, index)) = vlie_hir_queries::declaring_body(self.db, class_id) else {
            return;
        };
        let creator_bwsm = vlie_hir_queries::function_body(self.db, creator);
        let (inner_class, bodies) = match class_id.origin(self.db) {
            DeclOrigin::Anonymous { .. } => {
                let Some(info) = creator_bwsm.body.anonymous_classes.get(index as usize) else {
                    return;
                };
                (InnerClass::Anonymous(index), &info.bodies)
            }
            DeclOrigin::Local { .. } => {
                let Some(info) = creator_bwsm.body.local_classes.get(index as usize) else {
                    return;
                };
                (InnerClass::Local(index), &info.bodies)
            }
            _ => return,
        };
        let mut items: Vec<(rowan::TextSize, InnerMember)> = Vec::new();
        for (i, field) in bodies.fields.iter().enumerate() {
            let is_static = field
                .cst_ptr
                .node_in_file(
                    self.root,
                    vlie_hir_queries::body_base_offset(self.db, creator),
                )
                .is_some_and(|n| has_static_modifier(&n));
            if !is_static {
                items.push((field.cst_ptr.start_in_body(), InnerMember::Field(i as u32)));
            }
        }
        for (i, ptr) in bodies.initializers.iter().enumerate() {
            let is_static = ptr
                .node_in_file(
                    self.root,
                    vlie_hir_queries::body_base_offset(self.db, creator),
                )
                .is_some_and(|n| has_static_modifier(&n));
            if !is_static {
                items.push((ptr.start_in_body(), InnerMember::Initializer(i as u32)));
            }
        }
        items.sort_by_key(|(start, _)| *start);
        for (_, member) in items.into_iter().rev() {
            let init_func = creator.child(
                self.db,
                InnerStep {
                    class: inner_class,
                    member,
                },
            );
            self.steps
                .push(Step::RunInitializer(Box::new(InitializerTask {
                    init_func,
                    class_id,
                    this_refs: this_refs.to_vec(),
                    super_site,
                    suppressible,
                })));
        }
    }

    pub(super) fn run_initializer_task(&mut self, task: InitializerTask<'db>) {
        let mut refs = RefSet::default();
        for r in task.this_refs {
            refs.add_this(r);
        }
        self.call_stack.push(StackFrame {
            origin: WarningOrigin::Body(task.init_func),
            site: task.super_site,
            is_initializer: true,
            suppressible: task.suppressible,
        });
        self.enter_body(BodyEntry {
            func: task.init_func,
            class: task.class_id,
            is_constructor: false,
            is_initializer: true,
            refs,
            pushed_call_stack: true,
            pushed_active: false,
            return_mode: ReturnMode::Discard,
        });
    }

    pub(super) fn exit_body(&mut self) {
        let Some(mut finished) = self.frames.pop() else {
            return;
        };
        if finished.pushed_call_stack {
            self.call_stack.pop();
        }
        if finished.pushed_active {
            self.active.pop();
        }
        if finished.return_mode == ReturnMode::PushToCaller {
            let mut returned = std::mem::take(&mut finished.refs.return_refs);
            if finished.is_constructor {
                extend_unique(&mut returned, std::mem::take(&mut finished.refs.this_refs));
            }
            if let Some(caller) = self.frames.last_mut() {
                caller.push_val(returned);
            }
        }
    }

    pub(super) fn finish_new(&mut self, id: ExprId<'db>, has_outer: bool, arg_count: usize) {
        let Some(inputs) = self.pop_creation_inputs(has_outer, arg_count) else {
            return;
        };
        let Expr::New { args, outer, .. } = &inputs.bwsm.body.exprs[id] else {
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        };
        let target_ty = expr_class_type(self.db, &inputs.inference, id);
        let receiver_refs = self.receiver_refs_for_creation(
            inputs.class,
            &inputs.inference,
            *outer,
            inputs.outer_refs,
            target_ty,
        );
        let site = self.expr_range(id);
        let ctor_member = inputs
            .inference
            .constructor_resolution(id)
            .and_then(|d| match d.kind {
                DefKind::Constructor(m) => Some(m),
                _ => None,
            });
        let Some(target) = target_ty.or_else(|| ctor_member.map(|m| m.owner)) else {
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        };
        let index = ctor_member.filter(|m| m.owner == target).map(|m| m.index);
        self.invoke_constructor(
            target,
            index,
            Invocation {
                site,
                args,
                arg_refs: &inputs.arg_refs,
                receiver_refs,
                return_mode: ReturnMode::PushToCaller,
            },
        );
    }

    pub(super) fn finish_new_anonymous(
        &mut self,
        id: ExprId<'db>,
        anonymous_type_id: TypeId<'db>,
        has_outer: bool,
        arg_count: usize,
    ) {
        let Some(inputs) = self.pop_creation_inputs(has_outer, arg_count) else {
            return;
        };
        let Expr::NewAnonymous { args, outer, .. } = &inputs.bwsm.body.exprs[id] else {
            if let Some(frame) = self.frames.last_mut() {
                frame.push_val(Vec::new());
            }
            return;
        };
        let receiver_refs = self.receiver_refs_for_creation(
            inputs.class,
            &inputs.inference,
            *outer,
            inputs.outer_refs,
            Some(anonymous_type_id),
        );
        let site = self.expr_range(id);
        let suppressible = self
            .frames
            .last()
            .is_some_and(|f| f.suppressible(self.target_class));

        // The creation evaluates to `receiver_refs`; both superclass constructor
        // and anonymous initializers run with `ReturnMode::Discard`.
        if let Some(frame) = self.frames.last_mut() {
            frame.push_val(receiver_refs.clone());
        }
        if !receiver_refs.is_empty() {
            self.enqueue_inner_initializers(
                anonymous_type_id,
                &receiver_refs,
                site.unwrap_or_default(),
                suppressible,
            );
        }

        let super_ctor = inputs
            .inference
            .constructor_resolution(id)
            .and_then(|d| match d.kind {
                DefKind::Constructor(m) => Some(m),
                _ => None,
            });
        if let Some(member) = super_ctor
            && self.in_scope(member.owner)
        {
            self.invoke_constructor(
                member.owner,
                Some(member.index),
                Invocation {
                    site,
                    args,
                    arg_refs: &inputs.arg_refs,
                    receiver_refs,
                    return_mode: ReturnMode::Discard,
                },
            );
        } else {
            self.invoke_unknown(site, args, &inputs.arg_refs, &receiver_refs);
        }
    }

    fn pop_creation_inputs(
        &mut self,
        has_outer: bool,
        arg_count: usize,
    ) -> Option<CreationInputs<'db>> {
        let frame = self.frames.last_mut()?;
        let mut arg_refs = Vec::with_capacity(arg_count);
        for _ in 0..arg_count {
            arg_refs.push(frame.pop_val());
        }
        arg_refs.reverse();
        let outer_refs = if has_outer {
            frame.pop_val()
        } else {
            Vec::new()
        };
        Some(CreationInputs {
            bwsm: Arc::clone(&frame.bwsm),
            inference: Arc::clone(&frame.inference),
            arg_refs,
            outer_refs,
            class: frame.class,
        })
    }

    /// Match javac's `receiverRefsForConstructor`: an explicit outer qualifier
    /// `outer.new Inner()` uses the qualifier expression's type for the
    /// `OUTER` reference (so `this.new PrivateInner()` inside a public class
    /// carries the public qualifier type), while an implicit outer uses the
    /// constructed class's type.
    fn receiver_refs_for_creation(
        &mut self,
        current_class: TypeId<'db>,
        inference: &vlie_hir_queries::InferenceResult<'db>,
        outer: Option<ExprId<'db>>,
        outer_refs: Vec<RefVal<'db>>,
        target_ty: Option<TypeId<'db>>,
    ) -> Vec<RefVal<'db>> {
        if let Some(o) = outer {
            let outer_ty = expr_class_type(self.db, inference, o);
            let mut out = Vec::new();
            for r in outer_refs {
                if let Some(mapped) = r.to_outer(outer_ty) {
                    push_unique(&mut out, mapped);
                }
            }
            return out;
        }
        let Some(target) = target_ty else {
            return Vec::new();
        };
        self.implicit_outer_refs(current_class, target)
    }

    pub(super) fn implicit_outer_refs(
        &mut self,
        current_class: TypeId<'db>,
        target: TypeId<'db>,
    ) -> Vec<RefVal<'db>> {
        if !self.has_implicit_outer_instance(current_class, target) {
            return Vec::new();
        }
        let this_refs = self
            .frames
            .last()
            .map(|f| f.refs.this_refs.clone())
            .unwrap_or_default();
        let mut out = Vec::new();
        for r in this_refs {
            if let Some(mapped) = r.to_outer(Some(target)) {
                push_unique(&mut out, mapped);
            }
        }
        out
    }
}
