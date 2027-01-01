// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin jumps out of lambdas and functions: `break` and `continue` across a
//! lambda, and a `return` its lambda doesn't allow.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_types::InlineParamKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, BodyOwner, BodyWithSourceMap, ConventionSiteKind, DefKind, Expr, ExprId,
    FunctionLoc, HirNode, InferenceResult, InnerMember, LabelId, Pat, StmtId, each_child,
};
use vlie_inference_bodies::InlineCallee;
use vlie_item_tree::Modifiers;
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Db, resolve_target_versions};
use vlie_syntax_kind::SyntaxKind;

use crate::flow::unannotated;

/// Report the jumps of `bwsm` that a lambda or a function around them forbids.
pub(crate) fn collect<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    clean_parse: bool,
    out: &mut Vec<Diagnostic>,
) {
    let inlinable_params = collect_inlinable_params(db, func, bwsm, infer);
    Walker {
        db,
        func,
        bwsm,
        infer,
        clean_parse,
        inlinable_params,
        target_versions: None,
        implicit_expression_type: None,
        value_call_ranges: None,
        out,
    }
    .walk();
}

/// Whether `expr` is written as a `{ .. }` block.
pub(crate) fn is_block(bwsm: &BodyWithSourceMap<'_>, expr: ExprId<'_>) -> bool {
    bwsm.source_map
        .expr_source(expr)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == SyntaxKind::KT_BLOCK)
}

/// The property name and written type of the getter whose body `func` is, or
/// `None` for any other body.
pub(crate) fn getter_type<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    tree: &vlie_item_tree::ItemTree,
) -> Option<(vlie_item_tree::Name, Option<vlie_item_tree::TypeRef>)> {
    let inner = func.inner_step(db).map(|step| step.member);
    let is_getter = matches!(inner, Some(InnerMember::Accessor { setter: false, .. }))
        || matches!(func.owner(db), BodyOwner::Accessor { setter: false, .. }) && inner.is_none();
    if !is_getter {
        return None;
    }
    let property = match func.property_item(db, tree) {
        Some(property) => std::borrow::Cow::Borrowed(property),
        None => std::borrow::Cow::Owned(vlie_hir_queries::inner_property_item(db, func)?),
    };
    let ty = property
        .accessors
        .iter()
        .find(|accessor| !accessor.setter)
        .and_then(|getter| getter.return_type.clone())
        .or_else(|| property.type_ref.clone());
    Some((property.name.clone(), ty))
}

/// A frame on the jump-resolution stack: an enclosing loop, or a lambda /
/// anonymous-function boundary.
enum Frame {
    Loop(Option<LabelId>),
    /// A lambda-literal boundary. `true` when the lambda is passed to an
    /// inline-transparent parameter, so jumps may cross it.
    Lambda {
        transparent: bool,
    },
    /// A local named function (`fun a() { ... }` as a block statement) or an
    /// anonymous function-expression (`fun() { ... }`) boundary — both lower
    /// to the same `Expr::Lambda` shape (see [`BodyWithSourceMap::is_function_expression`]).
    /// Kotlin never inlines either literal form regardless of the parameter
    /// or scope it sits in, so this frame is never transparent: an unlabeled
    /// `return` inside it always targets that function itself (see
    /// [`DiagnosticKind::KReturnNotAllowed`]), and a `break`/`continue` can
    /// never cross it to reach a loop outside.
    LocalFunction {
        /// Whether it has an expression body and no written return type.
        implicit_expression_body: bool,
    },
}

enum Task<'db> {
    Visit(ExprId<'db>),
    VisitStmt(StmtId<'db>),
    VisitArgument {
        expr: ExprId<'db>,
        call: ExprId<'db>,
        index: usize,
    },
    PushFrame(Frame),
    PopFrame,
    CheckJump {
        expr: ExprId<'db>,
        label: Option<LabelId>,
        is_break: bool,
    },
    CheckReturn(ExprId<'db>),
    CheckCall(ExprId<'db>),
}

struct Walker<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    infer: &'a InferenceResult<'db>,
    /// Whether the body holds no `Expr::Missing`. A call that recovery
    /// changed can resolve to no callee, which makes its lambda look like one
    /// a `return` can't leave, so [`DiagnosticKind::KReturnNotAllowed`] reads
    /// a clean body only (REQ-2723).
    clean_parse: bool,
    /// Inlinable non-`crossinline` functional parameters of `func` and any
    /// enclosing `inline` function when `func` is a member of a nested object
    /// literal or local class.
    inlinable_params: FxHashSet<(FunctionLoc<'db>, BindingId<'db>)>,
    /// Lazily cached target versions for `func`'s file.
    target_versions: Option<vlie_core::TargetVersions>,
    /// Lazily cached result of whether `func` has an expression body with no
    /// written return type.
    implicit_expression_type: Option<bool>,
    /// Lazily built map of `ValueCall` convention sites for `func`'s body.
    value_call_ranges: Option<FxHashMap<ExprId<'db>, rowan::TextRange>>,
    out: &'a mut Vec<Diagnostic>,
}

impl<'a, 'db> Walker<'a, 'db> {
    fn walk(&mut self) {
        let mut tasks: Vec<_> = self.bwsm.body.roots().map(Task::Visit).collect();
        tasks.reverse();
        let mut frames = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Visit(expr) => self.schedule_expr(expr, &mut tasks),
                Task::VisitStmt(stmt) => self.schedule_children(HirNode::Stmt(stmt), &mut tasks),
                Task::VisitArgument { expr, call, index } => {
                    let literal = unannotated(&self.bwsm.body, expr);
                    if matches!(&self.bwsm.body.exprs[literal], Expr::Lambda { .. }) {
                        // Schedule annotation argument expressions outside the
                        // lambda frame, then schedule all lambda children
                        // (including parameter defaults) inside it.
                        let start = tasks.len();
                        let mut cur = expr;
                        while let Expr::Annotated {
                            expr: inner,
                            annotations,
                        } = &self.bwsm.body.exprs[cur]
                        {
                            for ann in annotations.iter() {
                                for &arg in ann.arguments.iter() {
                                    tasks.push(Task::Visit(arg));
                                }
                            }
                            cur = *inner;
                        }
                        tasks[start..].reverse();
                        tasks.push(Task::PopFrame);
                        self.schedule_children(HirNode::Expr(literal), &mut tasks);
                        tasks.push(Task::PushFrame(self.lambda_frame(literal, call, index)));
                    } else {
                        tasks.push(Task::Visit(expr));
                    }
                }
                Task::PushFrame(frame) => frames.push(frame),
                Task::PopFrame => {
                    frames.pop();
                }
                Task::CheckJump {
                    expr,
                    label,
                    is_break,
                } => self.check_jump(expr, label, &frames, is_break),
                Task::CheckReturn(expr) => self.check_return(expr, &frames),
                Task::CheckCall(expr) => self.check_call(expr, &frames),
            }
        }
    }

    fn schedule_expr(&self, expr: ExprId<'db>, tasks: &mut Vec<Task<'db>>) {
        // Push tasks in reverse execution order so a frame encloses exactly
        // its own descendants and a jump's value is visited before its check.
        match &self.bwsm.body.exprs[expr] {
            Expr::Loop { body, step, label } => {
                tasks.push(Task::PopFrame);
                tasks.extend(step.map(Task::Visit));
                tasks.push(Task::Visit(*body));
                tasks.push(Task::PushFrame(Frame::Loop(*label)));
            }
            // A label that no loop has is K19004 or K19005 of the syntax
            // analysis, and lowers to no label.
            Expr::Break { value, .. }
                if self.bwsm.source_map.unresolved_jump_label(&expr).is_some() =>
            {
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Continue { .. }
                if self.bwsm.source_map.unresolved_jump_label(&expr).is_some() => {}
            Expr::Break { label, value } => {
                tasks.push(Task::CheckJump {
                    expr,
                    label: *label,
                    is_break: true,
                });
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Continue { label } => tasks.push(Task::CheckJump {
                expr,
                label: *label,
                is_break: false,
            }),
            Expr::Return { value, target } => {
                // A labeled return to a loop belongs to the structural
                // K19006 check. A return to a lambda's label is local to it.
                // Resolution handles other labels, including implicit call
                // labels that this frame-only walk cannot resolve.
                if target.is_none() && self.bwsm.source_map.unresolved_jump_label(&expr).is_none() {
                    tasks.push(Task::CheckReturn(expr));
                }
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                if !self.inlinable_params.is_empty() {
                    tasks.push(Task::CheckCall(expr));
                }
                tasks.extend(args.iter().enumerate().rev().map(|(index, &arg)| {
                    Task::VisitArgument {
                        expr: arg,
                        call: expr,
                        index,
                    }
                }));
                tasks.extend(receiver.map(Task::Visit));
                tasks.extend(outer.map(Task::Visit));
            }
            Expr::Lambda { .. } => {
                let frame = if self.bwsm.is_function_expression(expr) {
                    self.local_function_frame(expr)
                } else {
                    Frame::Lambda { transparent: false }
                };
                tasks.push(Task::PopFrame);
                // Standalone literals visit parameter defaults before the body.
                self.schedule_children(HirNode::Expr(expr), tasks);
                tasks.push(Task::PushFrame(frame));
            }
            _ => self.schedule_children(HirNode::Expr(expr), tasks),
        }
    }

    fn schedule_children(&self, node: HirNode<'db>, tasks: &mut Vec<Task<'db>>) {
        let start = tasks.len();
        each_child(&self.bwsm.body, node, |child| {
            tasks.push(match child {
                HirNode::Expr(expr) => Task::Visit(expr),
                HirNode::Stmt(stmt) => Task::VisitStmt(stmt),
            });
        });
        tasks[start..].reverse();
    }

    /// The frame to push for a lambda-literal argument (`arg`) at position
    /// `arg_index` of the call `call_expr`: [`Frame::LocalFunction`] for an
    /// anonymous function-expression literal (`fun() { ... }`), which is
    /// never inline-transparent regardless of the parameter it binds to,
    /// otherwise [`Frame::Lambda`] with transparency from the resolved
    /// callee's `inline`/`noinline`/`crossinline` modifiers.
    fn lambda_frame(&self, arg: ExprId<'db>, call_expr: ExprId<'db>, arg_index: usize) -> Frame {
        if self.bwsm.is_function_expression(arg) {
            return self.local_function_frame(arg);
        }
        let transparent = self
            .lambda_arg_is_inline_transparent(call_expr, arg_index)
            .unwrap_or(false);
        Frame::Lambda { transparent }
    }

    fn local_function_frame(&self, literal: ExprId<'db>) -> Frame {
        let implicit_expression_body = matches!(
            &self.bwsm.body.exprs[literal],
            Expr::Lambda { return_type: None, body, .. } if !is_block(self.bwsm, *body)
        );
        Frame::LocalFunction {
            implicit_expression_body,
        }
    }

    /// Flag a `break`/`continue` whose target loop can only be reached by
    /// crossing a non-inline-transparent lambda boundary.
    fn check_jump(
        &mut self,
        jump: ExprId<'db>,
        label: Option<LabelId>,
        frames: &[Frame],
        is_break: bool,
    ) {
        let mut crossed_opaque = false;
        let mut crossed_inline = false;
        let mut found_target = false;
        for frame in frames.iter().rev() {
            match frame {
                Frame::Lambda { transparent } => {
                    if *transparent {
                        crossed_inline = true;
                    } else {
                        crossed_opaque = true;
                    }
                }
                // A local named function or anonymous function-expression
                // boundary is never crossed by break/continue — a loop
                // outside it is unreachable, same as reaching no loop at all
                // (handled by the structural K19001/K19002 outside-loop
                // checks, not here).
                Frame::LocalFunction { .. } => break,
                Frame::Loop(loop_label) => {
                    // Unlabeled jump → nearest loop; labeled jump → the loop
                    // carrying that label.
                    if label.is_none() || label == *loop_label {
                        found_target = true;
                        break;
                    }
                }
            }
        }

        // No enclosing loop at all is a "jump outside loop" — reported by the
        // syntax analysis (K19001/K19002), not here.
        if !found_target {
            return;
        }
        let kind = match (crossed_opaque, is_break) {
            (true, true) => DiagnosticKind::KNonLocalBreakInNonInlineLambda,
            (true, false) => DiagnosticKind::KNonLocalContinueInNonInlineLambda,
            (false, _)
                if crossed_inline
                    && !self
                        .target_versions()
                        .kotlin_feature_enabled("BreakContinueInInlineLambdas") =>
            {
                DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
            }
            (false, _) => return,
        };
        if let Some(range) = self.expr_range(jump) {
            self.out.push(Diagnostic::new(kind, range));
        }
    }

    /// Flag an unlabeled `return` (K19009 `KReturnNotAllowed`) that resolves
    /// to no targetable enclosing function frame: walking the frame stack
    /// from innermost outward, the walk stops as soon as it finds a legal
    /// target — a local named/anonymous function-expression boundary (a local
    /// return to that function itself) or the bottom of the stack (a
    /// non-local return to the enclosing named function, legal only because
    /// every lambda frame crossed to get there was inline-transparent) — or,
    /// first, a non-transparent lambda frame, which makes the return illegal.
    ///
    /// A legal return that crosses a lambda to reach a function with an
    /// expression body and no written return type is K20002 once both
    /// return-in-expression-body features are on; syntax analysis reports the
    /// returns that cross none.
    ///
    /// Reads a clean body only (`self.clean_parse`).
    fn check_return(&mut self, ret: ExprId<'db>, frames: &[Frame]) {
        if !self.clean_parse {
            return;
        }
        let mut crossed_lambda = false;
        let mut target = None;
        for frame in frames.iter().rev() {
            match frame {
                // A local return to the enclosing named/anonymous function
                // itself: always legal.
                Frame::LocalFunction {
                    implicit_expression_body,
                } => {
                    target = Some(*implicit_expression_body);
                    break;
                }
                Frame::Lambda { transparent: true } => crossed_lambda = true,
                Frame::Lambda { transparent: false } => {
                    self.report(DiagnosticKind::KReturnNotAllowed, ret);
                    return;
                }
                Frame::Loop(_) => {}
            }
        }
        // Every frame crossed (if any) was an inline-transparent lambda: a
        // legal return to the target function.
        if crossed_lambda {
            let implicit = match target {
                Some(implicit) => implicit,
                None => self.body_has_implicit_expression_type(),
            };
            if implicit && self.returns_through_lambdas_forbidden() {
                self.report(DiagnosticKind::KReturnInFunctionWithExpressionBody, ret);
            }
        }
    }

    fn target_versions(&mut self) -> &vlie_core::TargetVersions {
        self.target_versions
            .get_or_insert_with(|| resolve_target_versions(self.db, self.func.file(self.db)))
    }

    /// Whether the body under analysis is a function's or a getter's
    /// expression body with no written return type.
    fn body_has_implicit_expression_type(&mut self) -> bool {
        if let Some(cached) = self.implicit_expression_type {
            return cached;
        }
        let computed = self
            .db
            .lookup_file(self.func.file(self.db))
            .is_some_and(|sf| {
                let tree = item_tree(self.db, sf);
                if let Some(function) = self.func.declaration(self.db, tree) {
                    return function.has_expression_body && function.return_type.is_none();
                }
                getter_type(self.db, self.func, tree).is_some_and(|(_, ty)| ty.is_none())
                    && self
                        .bwsm
                        .body
                        .body_expr
                        .is_some_and(|body| !is_block(self.bwsm, body))
            });
        self.implicit_expression_type = Some(computed);
        computed
    }

    fn returns_through_lambdas_forbidden(&mut self) -> bool {
        let versions = self.target_versions();
        versions.kotlin_feature_enabled("AllowReturnInExpressionBodyWithExplicitType")
            && versions
                .kotlin_feature_enabled("ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases")
    }

    fn report(&mut self, kind: DiagnosticKind, expr: ExprId<'db>) {
        if let Some(range) = self.expr_range(expr) {
            self.out.push(Diagnostic::new(kind, range));
        }
    }

    fn expr_range(&self, expr: ExprId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .expr_source(expr)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.range_in_body())
    }

    fn value_call_range(&mut self, call_expr: ExprId<'db>) -> Option<rowan::TextRange> {
        let range = self
            .value_call_ranges
            .get_or_insert_with(|| {
                let mut map = FxHashMap::default();
                for site in self.bwsm.source_map.convention_sites() {
                    if site.kind == ConventionSiteKind::ValueCall {
                        map.entry(site.expr).or_insert_with(|| site.range_in_body());
                    }
                }
                map
            })
            .get(&call_expr)
            .copied();
        range.or_else(|| self.expr_range(call_expr))
    }

    /// Whether a non-local return targeting `owner` is legal at the current
    /// point in the walk: `owner` must be the current function (not across an
    /// object literal or local class boundary) and every enclosing frame must
    /// be inline-transparent.
    fn non_local_return_allowed(&self, owner: FunctionLoc<'db>, frames: &[Frame]) -> bool {
        if owner != self.func {
            return false;
        }
        for frame in frames.iter().rev() {
            match frame {
                Frame::LocalFunction { .. } | Frame::Lambda { transparent: false } => return false,
                Frame::Lambda { transparent: true } | Frame::Loop(_) => {}
            }
        }
        true
    }

    /// If `expr` refers to an inlinable non-`crossinline` parameter of an
    /// enclosing `inline` function, return that parameter's owning function.
    fn resolve_inlinable_param(&self, expr: ExprId<'db>) -> Option<FunctionLoc<'db>> {
        let expr = unannotated(&self.bwsm.body, expr);
        let key = match &self.bwsm.body.exprs[expr] {
            Expr::LocalRef(binding) => (self.func, *binding),
            Expr::Path(_) => {
                let def = self.infer.path_resolutions.get(expr)?;
                let DefKind::Local {
                    body_owner,
                    binding,
                } = def.kind
                else {
                    return None;
                };
                (body_owner, binding)
            }
            _ => return None,
        };
        self.inlinable_params.contains(&key).then_some(key.0)
    }

    /// Flag usages of an enclosing `inline` function's inlinable non-`crossinline`
    /// parameter where non-local returns are not allowed (`K19009`,
    /// `kotlinc["NON_LOCAL_RETURN_NOT_ALLOWED"]`):
    /// - invoking the parameter (implicitly `p(...)`, explicitly `p.invoke(...)`,
    ///   or infix `p invoke ...`) inside a non-inline context;
    /// - forwarding the parameter to a `crossinline` parameter of another inline
    ///   function, or to an inline parameter from inside a non-inline context.
    fn check_call(&mut self, call_expr: ExprId<'db>, frames: &[Frame]) {
        if !self.clean_parse || self.inlinable_params.is_empty() {
            return;
        }
        let Expr::Call {
            receiver,
            method_name,
            args,
            ..
        } = &self.bwsm.body.exprs[call_expr]
        else {
            return;
        };

        if let Some(def) = self.infer.value_callee(call_expr)
            && let DefKind::Local {
                body_owner,
                binding,
            } = def.kind
            && self.inlinable_params.contains(&(body_owner, binding))
            && !self.non_local_return_allowed(body_owner, frames)
            && let Some(range) = self.value_call_range(call_expr)
        {
            self.out
                .push(Diagnostic::new(DiagnosticKind::KReturnNotAllowed, range));
        }

        if let Some(recv) = *receiver
            && method_name == vlie_name_resolution::ConventionName::Invoke.as_str()
            && let Some(owner) = self.resolve_inlinable_param(recv)
            && !self.non_local_return_allowed(owner, frames)
            && let Some(range) = self.expr_range(recv)
        {
            self.out
                .push(Diagnostic::new(DiagnosticKind::KReturnNotAllowed, range));
        }

        for (index, &arg) in args.iter().enumerate() {
            let Some(owner) = self.resolve_inlinable_param(arg) else {
                continue;
            };
            let Some(kind) = self.call_arg_inline_kind(call_expr, index) else {
                continue;
            };
            let disallowed = match kind {
                InlineParamKind::Crossinline => true,
                InlineParamKind::Inline => !self.non_local_return_allowed(owner, frames),
                InlineParamKind::NonInline | InlineParamKind::Noinline => false,
            };
            if disallowed && let Some(range) = self.expr_range(arg) {
                self.out
                    .push(Diagnostic::new(DiagnosticKind::KReturnNotAllowed, range));
            }
        }
    }

    fn call_arg_inline_kind(
        &self,
        call_expr: ExprId<'db>,
        arg_index: usize,
    ) -> Option<InlineParamKind> {
        let selected = self
            .infer
            .call_resolutions
            .get(call_expr)
            .and_then(|def| match &def.kind {
                DefKind::Function(member) => {
                    Some(InlineCallee::Function(member.owner, member.index))
                }
                _ => None,
            })
            .or_else(|| {
                self.infer
                    .constructor_resolution(call_expr)
                    .and_then(|def| match &def.kind {
                        DefKind::Constructor(member) => {
                            Some(InlineCallee::Constructor(member.owner, member.index))
                        }
                        _ => None,
                    })
            });
        vlie_inference_bodies::inline_argument_kind(
            self.db,
            self.func.file(self.db),
            self.bwsm,
            call_expr,
            arg_index,
            selected,
            |expr| self.infer.expr_types.get(expr),
        )
    }

    fn lambda_arg_is_inline_transparent(
        &self,
        call_expr: ExprId<'db>,
        arg_index: usize,
    ) -> Option<bool> {
        self.call_arg_inline_kind(call_expr, arg_index)
            .map(|kind| kind == InlineParamKind::Inline)
    }
}

/// Collect the inlinable non-`crossinline` functional parameters of `func` and
/// any enclosing `inline` function or `inline` property setter when `func`
/// lives inside an object literal or local class.
fn collect_inlinable_params<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
) -> FxHashSet<(FunctionLoc<'db>, BindingId<'db>)> {
    let mut out = FxHashSet::default();
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return out;
    };
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let mut current = func;
    loop {
        let inner = current.inner_step(db).map(|step| step.member);
        let is_setter = matches!(inner, Some(InnerMember::Accessor { setter: true, .. }))
            || matches!(current.owner(db), BodyOwner::Accessor { setter: true, .. })
                && inner.is_none();
        if let Some(decl) = current.declaration(db, tree)
            && decl.modifiers.is_inline()
        {
            if current == func {
                collect_func_inlinable_params(db, current, &decl, bwsm, infer, &mut out);
            } else {
                let owner_body = vlie_hir_queries::function_body(db, current);
                let owner_infer = vlie_inference_bodies::inference(db, current);
                collect_func_inlinable_params(
                    db,
                    current,
                    &decl,
                    &owner_body,
                    &owner_infer,
                    &mut out,
                );
            }
        } else if is_setter
            && let Some(prop) = current
                .property_item(db, tree)
                .map(std::borrow::Cow::Borrowed)
                .or_else(|| {
                    vlie_hir_queries::inner_property_item(db, current).map(std::borrow::Cow::Owned)
                })
            && (prop.modifiers.is_inline()
                || prop
                    .accessors
                    .iter()
                    .any(|acc| acc.setter && acc.modifiers.is_inline()))
        {
            if current == func {
                collect_setter_inlinable_params(db, current, bwsm, infer, &mut out);
            } else {
                let owner_body = vlie_hir_queries::function_body(db, current);
                let owner_infer = vlie_inference_bodies::inference(db, current);
                collect_setter_inlinable_params(db, current, &owner_body, &owner_infer, &mut out);
            }
        }
        if inner.is_none() {
            break;
        }
        current = current.parent(db);
    }
    out
}

fn collect_func_inlinable_params<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
    decl: &vlie_item_tree::FunctionItem,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    out: &mut FxHashSet<(FunctionLoc<'db>, BindingId<'db>)>,
) {
    for (param, &pat_id) in decl.params.iter().zip(bwsm.body.params.iter()) {
        if param.modifiers.contains(Modifiers::NOINLINE)
            || param.modifiers.contains(Modifiers::CROSSINLINE)
        {
            continue;
        }
        let Pat::Bind { binding, .. } = bwsm.body.pats[pat_id] else {
            continue;
        };
        let Some(ty) = infer.binding_types.get(binding) else {
            continue;
        };
        if vlie_inference_bodies::is_kotlin_function_type(db, *ty) {
            out.insert((owner, binding));
        }
    }
}

fn collect_setter_inlinable_params<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    out: &mut FxHashSet<(FunctionLoc<'db>, BindingId<'db>)>,
) {
    for &pat_id in bwsm.body.params.iter() {
        let Pat::Bind { binding, .. } = bwsm.body.pats[pat_id] else {
            continue;
        };
        let Some(ty) = infer.binding_types.get(binding) else {
            continue;
        };
        if vlie_inference_bodies::is_kotlin_function_type(db, *ty) {
            out.insert((owner, binding));
        }
    }
}
