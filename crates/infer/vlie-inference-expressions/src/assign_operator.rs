// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The operator a Kotlin compound assignment `a op= b` selects (Kotlin
//! specification, "Compound assignments"): the assignment operator
//! `a.opAssign(b)`, which mutates the value `a` holds, or the value operator
//! `a = a.op(b)`, which writes a new value to `a`. Each is applicable when a
//! member of `a`'s type or an extension in scope whose receiver `a`'s type
//! satisfies accepts `b`, and the value operator also needs its result to be
//! assignable back to `a`. Where both apply, a target that can't be
//! reassigned takes the assignment operator and any other is ambiguous. A
//! Kotlin built-in type takes the operators the language gives it instead,
//! because its JVM signatures can't tell a read-only collection from a
//! mutable one. Flow analysis reads the selection to tell whether the
//! assignment writes its target local, and the function it calls is recorded
//! with those of the other operators.

use smol_str::SmolStr;
use vlie_declaration_types::MemberDeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BinaryOp, CompoundAssignOperator, Expr, ExprId};
use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_item_tree::Modifiers;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::{operator_attribution, operator_overload_selection};
use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use crate::operator_attribution::IndexedWrite;
use crate::operator_overload_selection::{Selected, Selection};
use crate::operator_report::{self, Reported};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::WriteKind;
use vlie_inference_type_attribution::operator_lookup_result::Miss;

/// Record the operator the Kotlin compound assignment `expr_id`, `target op=
/// value`, selects. Nothing is recorded when neither operator applies or
/// kotlinc finds the two ambiguous, which are reported at the operator
/// unless the assignment is `reported` already, or when an operand's type is
/// unknown. Returns the type of the value that the value operator writes.
pub fn record_kotlin_compound_assignment<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    op: BinaryOp,
    reported: bool,
) -> Option<InferTy<'db>> {
    let (assign_name, value_name) = operator_names(op)?;
    // A body typed again keeps only its last selection.
    ctx.compound_assign_operators.remove(&expr_id);
    ctx.operator_resolutions.remove(&expr_id);
    ctx.operator_resolutions.remove(&target);
    let mut assignment = Assignment {
        expr_id,
        target,
        receiver: ctx.expr_ty(target),
        args: [value],
        arg_tys: operator_overload_selection::argument_types(ctx, &[value]),
        op,
    };
    if operator_overload_selection::is_unknown(ctx.db, &assignment.receiver) {
        return None;
    }
    let diagnostics = ctx.in_progress.diagnostics.len();
    // Like a standalone built-in operator, the value operator of an update
    // needs a receiver smart cast only when its declared receiver cannot
    // supply the operation (for instance String?.plus can supply it).
    if operator_attribution::is_built_in(ctx, value_name, &assignment.receiver, &assignment.args) {
        operator_attribution::settle_receiver::<Walk>(
            ctx,
            expr_id,
            target,
            value_name,
            &assignment.args,
            &assignment.arg_tys,
        );
        assignment.receiver = ctx.expr_ty(target);
    }
    let stored = if operator_attribution::is_built_in(
        ctx,
        value_name,
        &assignment.receiver,
        &assignment.args,
    ) {
        operator_attribution::settle_built_in_operands(
            ctx,
            value_name,
            &assignment.receiver,
            &assignment.args,
        );
        Some(assignment.take_built_in::<Walk>(ctx))
    } else {
        assignment.take_declared::<Walk>(ctx, assign_name, value_name)
    };
    if reported {
        ctx.in_progress.diagnostics.truncate(diagnostics);
    }
    stored
}

/// A Kotlin compound assignment whose target's type is known.
struct Assignment<'db> {
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    /// The type of the target.
    receiver: InferTy<'db>,
    args: [ExprId<'db>; 1],
    arg_tys: Vec<InferTy<'db>>,
    op: BinaryOp,
}

impl<'db> Assignment<'db> {
    fn call(&self, name: ConventionName) -> ReceiverCall<'_, 'db> {
        ReceiverCall {
            expr_id: self.expr_id,
            method_name: name.as_str(),
            args: &self.args,
            arg_tys: &self.arg_tys,
            type_args: &[],
            pass: vlie_inference_type_attribution::invocation_types::Pass::Final,
        }
    }

    /// Take the value operator that a built-in class declares for both
    /// operands, whose result the walk types itself.
    fn take_built_in<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
    ) -> InferTy<'db> {
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Value);
        let value = ctx.expr_ty(self.args[0]);
        let stored =
            vlie_inference_operand_attribution::numeric_and_condition_attribution::binary_op_combine(
                ctx,
                self.expr_id,
                self.receiver.clone(),
                value,
                self.op,
            );
        self.write_back::<Walk>(ctx, stored.clone());
        stored
    }

    /// The type of the values the target can hold, a variable's or member
    /// property's declared one whatever its smart cast.
    fn written_type(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        if let Some(local) = ctx.resolve_local(self.target)
            && let Some(ty) = ctx.binding_types.get(&local)
        {
            return vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty);
        }
        if let Some(pending) = ctx.in_progress.pending_local_smartcasts.get(&self.target) {
            return pending.declared;
        }
        if let Some(unstable) = ctx.in_progress.unstable_smartcasts.get(&self.target) {
            return unstable.declared;
        }
        if let Some(declared) = self.declared_member_property_type(ctx) {
            return declared;
        }
        vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &self.receiver)
    }

    /// Declared type of a smart-cast member or extension property target.
    fn declared_member_property_type(&self, ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
        if !ctx.smart_casts.contains(&self.target) {
            return None;
        }
        if let Some((declared, _)) = ctx.smart_cast_declared_types.get(&self.target) {
            return Some(*declared);
        }
        let (owner, member_index) = ctx
            .in_progress
            .field_resolutions
            .get(self.target)
            .copied()
            .flatten()
            .or_else(
                || match ctx.in_progress.path_resolutions.get(self.target)? {
                    ResolvedName::Member {
                        owner,
                        member_index,
                    }
                    | ResolvedName::Extension {
                        receiver: owner,
                        member_index,
                    } => Some((*owner, *member_index)),
                    _ => None,
                },
            )?;
        let dispatch = ctx
            .in_progress
            .dispatch_receiver_types
            .get(&self.target)
            .copied();
        let resolved_ext = ResolvedName::Extension {
            receiver: owner,
            member_index,
        };
        if let Some(prop) = vlie_inference_context::state::Candidate::extension_property(
            ctx,
            &resolved_ext,
            dispatch,
        ) {
            let ext_recv = match &ctx.bwsm.body.exprs[self.target] {
                Expr::FieldAccess { receiver, .. } => Some(vlie_inference_receiver_lookup::overload_inputs::arg_type(
                    ctx,
                    &ctx.expr_ty(*receiver),
                )),
                _ => vlie_inference_candidate_preparation::extension_property_lookup::implicit_receiver_of(
                    ctx,
                    self.target,
                    &resolved_ext,
                ),
            }?;
            let ty =
                vlie_inference_candidate_preparation::delegate_extension_probe::extension_probe(
                    ctx, &prop, ext_recv,
                )?
                .probe();
            return (!ty.has_error(ctx.db)).then_some(ty);
        }
        let receiver_ty = match &ctx.bwsm.body.exprs[self.target] {
            Expr::FieldAccess { receiver, .. } => {
                vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ctx.expr_ty(*receiver))
            }
            _ => dispatch.unwrap_or_else(|| {
                vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_property(
                    ctx,
                    owner,
                    member_index,
                )
            }),
        };
        let ty = vlie_inference_candidate_preparation::value_member_lookup::member_type_from_index_via_receiver(
            ctx,
            owner,
            member_index,
            receiver_ty,
        );
        let resolved = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &ty);
        (!resolved.has_error(ctx.db)).then_some(resolved)
    }

    /// Take the assignment operator `assign_name` or the value operator
    /// `value_name`, as the functions the two select and the target decide.
    /// Returns the type of the value that the value operator writes.
    fn take_declared<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        assign_name: ConventionName,
        value_name: ConventionName,
    ) -> Option<InferTy<'db>> {
        let (assign_call, value_call) = (self.call(assign_name), self.call(value_name));
        let target_ty =
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &self.receiver);
        let only = built_in(ctx, target_ty, self.op);
        let select = |name: &ReceiverCall<'_, 'db>| {
            operator_overload_selection::select::<Walk>(ctx, name, self.target, &self.receiver)
        };
        let assign = match only {
            Some(CompoundAssignOperator::Value) => None,
            _ => Some(select(&assign_call)),
        };
        let value = match only {
            Some(CompoundAssignOperator::Assign) => None,
            _ => Some(select(&value_call)),
        };
        if matches!(assign, Some(Selection::Unknown)) || matches!(value, Some(Selection::Unknown)) {
            return None;
        }
        match (assign, value) {
            (Some(Selection::Unique(assign)), Some(Selection::Unique(value))) => {
                self.take_applicable::<Walk>(ctx, *assign, assign_name, &value, &value_call);
            }
            (Some(Selection::Unique(function)), _) => {
                self.take_assign::<Walk>(ctx, *function, assign_name);
            }
            (_, Some(Selection::Unique(function))) => {
                if let Some(range) =
                    vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, self.target)
                {
                    vlie_inference_context::pcla::report_stub_receiver(ctx, range);
                }
                let function = function
                    .settle_update_receiver::<Walk>(ctx, &value_call, self.target)
                    .unwrap_or(function);
                let receiver = ctx.expr_ty(self.target);
                if let Some(resolved) = function.resolved_name() {
                    vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                        ctx,
                        self.expr_id,
                        self.target,
                        &receiver,
                        &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                            resolved,
                            member_name: value_name.as_str(),
                            arity: 1,
                        },
                    );
                }
                let return_target = if !self.has_indexed_set_write(ctx) {
                    let written = self.written_type(ctx);
                    let probed = function.probe_result_type(ctx, &value_call, Some(written));
                    let probed_ty =
                        vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &probed);
                    if !ctx.reads_if(|| assignable(ctx, probed_ty, written)) {
                        if !probed_ty.has_error(ctx.db)
                            && !probed_ty.has_solver_state(ctx.db)
                            && !written.has_error(ctx.db)
                            && !written.has_solver_state(ctx.db)
                        {
                            let range = operator_attribution::operator_range(ctx, self.expr_id);
                            if !range.is_empty() {
                                let printer = ctx.type_printer();
                                let (found, expected) = (
                                    printer.display_type(probed_ty),
                                    printer.display_type(written),
                                );
                                ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                                    DiagnosticKind::KTypeMismatch,
                                    range,
                                    [SmolStr::new(&found), SmolStr::new(&expected)],
                                ));
                            }
                        }
                        return None;
                    }
                    Some(written)
                } else {
                    None
                };
                operator_attribution::record(ctx, self.expr_id, &function);
                let stored = operator_attribution::result_type_with_target::<Walk>(
                    ctx,
                    &value_call,
                    &receiver,
                    *function,
                    return_target,
                );
                return Some(self.take_value::<Walk>(ctx, stored));
            }
            // kotlinc reports the assignment operator unless only the value
            // operator's name resolves.
            (Some(assign), value) => {
                let unresolved = |call: &ReceiverCall<'_, 'db>, missed: &Selection<'db>| {
                    operator_report::is_unresolved::<Walk>(ctx, call, target_ty, missed)
                };
                let (call, missed) = match &value {
                    Some(value)
                        if unresolved(&assign_call, &assign) && !unresolved(&value_call, value) =>
                    {
                        (&value_call, value)
                    }
                    _ => (&assign_call, &assign),
                };
                operator_attribution::report_at_operator::<Walk>(ctx, call, &self.receiver, missed);
            }
            (None, Some(value)) => {
                operator_attribution::report_at_operator::<Walk>(
                    ctx,
                    &value_call,
                    &self.receiver,
                    &value,
                );
            }
            (None, None) => {}
        }
        None
    }

    /// Take one of the operators `assign` and `value`, which both apply.
    fn take_applicable<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        assign: Selected<'db>,
        assign_name: ConventionName,
        value: &Selected<'db>,
        value_call: &ReceiverCall<'_, 'db>,
    ) {
        let written = (!self.has_indexed_set_write(ctx)).then(|| self.written_type(ctx));
        let stored = value.probe_result_type(ctx, value_call, written);
        let value_assignable = match written {
            Some(written) => ctx.reads_if(|| {
                assignable(
                    ctx,
                    vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &stored),
                    written,
                )
            }),
            None => true,
        };
        if !value_assignable {
            self.take_assign::<Walk>(ctx, assign, assign_name);
            return;
        }
        match self.reassignable::<Walk>(ctx, stored) {
            Some(false) => self.take_assign::<Walk>(ctx, assign, assign_name),
            Some(true) => {
                let range = operator_attribution::operator_range(ctx, self.expr_id);
                vlie_inference_call_selection::kotlin_call_diagnostics::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KOverloadResolutionAmbiguity,
                    range,
                    &format!(
                        "{}=",
                        vlie_inference_receiver_lookup::operand_types::binary_symbol(self.op)
                    ),
                );
            }
            None => {}
        }
    }

    fn take_assign<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        function: Selected<'db>,
        assign_name: ConventionName,
    ) {
        if let Some(range) =
            vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, self.target)
        {
            vlie_inference_context::pcla::report_stub_receiver(ctx, range);
        }
        let base =
            function.settle_update_receiver::<Walk>(ctx, &self.call(assign_name), self.target);
        let function = base.map_or(function, |base| *base);
        let receiver = ctx.expr_ty(self.target);
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Assign);
        function.settle_arguments::<Walk>(ctx, &self.call(assign_name));
        operator_attribution::record(ctx, self.expr_id, &function);
        if let Some(resolved) = function.resolved_name() {
            vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                ctx,
                self.expr_id,
                self.target,
                &receiver,
                &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                    resolved,
                    member_name: assign_name.as_str(),
                    arity: 1,
                },
            );
        }
        let call = self.call(assign_name);
        let java = operator_overload_selection::is_java_method(ctx, &function);
        let result = operator_attribution::result_type::<Walk>(ctx, &call, &receiver, function);
        self.check_assign_result(ctx, assign_name, &result, java);
    }

    /// K18001 at the assignment operator `assign_name` whose function
    /// returns `result`, a known type other than `Unit`.
    fn check_assign_result(
        &self,
        ctx: &mut InferenceContext<'db>,
        assign_name: ConventionName,
        result: &InferTy<'db>,
        java: bool,
    ) {
        if operator_overload_selection::is_unknown(ctx.db, result) {
            return;
        }
        let result = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, result);
        if result.has_error(ctx.db) || result.has_solver_state(ctx.db) {
            return;
        }
        let range = operator_attribution::operator_range(ctx, self.expr_id);
        if range.is_empty() || vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, result) {
            return;
        }
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new(assign_name.as_str()), SmolStr::new(found)],
        ));
        if java {
            vlie_inference_call_selection::kotlin_call_diagnostics::report_kotlin_overload(
                ctx,
                DiagnosticKind::KOperatorModifierRequired,
                range,
                assign_name.as_str(),
            );
        }
    }

    /// Take the value operator, whose result, of type `stored`, the
    /// assignment writes to its target.
    fn take_value<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        stored: InferTy<'db>,
    ) -> InferTy<'db> {
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Value);
        self.write_back::<Walk>(ctx, stored.clone());
        stored
    }

    /// Resolve the `set` that `a[i] op= v` stores the value operator's
    /// result, of type `stored`, with. Without one kotlinc finds no `op=`.
    fn write_back<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        stored: InferTy<'db>,
    ) {
        if let Some(write) = IndexedWrite::of(ctx, self.target, self.expr_id, stored) {
            let selection = match write.select::<Walk>(ctx) {
                Selection::Absent(Miss::Arguments(_)) => Selection::Absent(Miss::Receiver),
                selection => selection,
            };
            let at = Reported::at(operator_attribution::operator_range(ctx, self.expr_id));
            write.settle::<Walk>(ctx, selection, at, WriteKind::WriteBack, None);
        }
    }

    /// Whether the target is a non-array index expression whose write-back is
    /// judged by an operator `set` overload (so `plus` may return a type
    /// accepted by `set` that differs from the type `get` returns).
    fn has_indexed_set_write(&self, ctx: &InferenceContext<'db>) -> bool {
        let Some((base, _)) = operator_attribution::index_target(ctx, self.target) else {
            return false;
        };
        !matches!(
            ctx.access_receiver_ty(self.target, base),
            InferTy::Resolved(ty) if vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some()
        )
    }

    /// Whether a value of type `stored` can be written to the target: a
    /// `var`, an array's element or an index expression whose `set` takes
    /// the value. `None` when the target's declaration isn't known.
    fn reassignable<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        stored: InferTy<'db>,
    ) -> Option<bool> {
        let mut target = self.target;
        loop {
            target = match &ctx.bwsm.body.exprs[target] {
                Expr::Annotated { expr, .. } => *expr,
                Expr::SafeCall { call, .. } => *call,
                _ => break,
            };
        }
        if operator_attribution::index_target(ctx, target).is_some() {
            let Some(write) = IndexedWrite::of(ctx, target, self.expr_id, stored) else {
                return Some(true);
            };
            return match write.select::<Walk>(ctx) {
                Selection::Unique(_) => Some(true),
                Selection::Ambiguous | Selection::Absent(_) => Some(false),
                Selection::Unknown => None,
            };
        }
        if !matches!(
            ctx.bwsm.body.exprs[target],
            Expr::Path(_) | Expr::FieldAccess { .. }
        ) {
            return Some(false);
        }
        if let Some(local) = ctx.resolve_local(target) {
            return Some(ctx.bwsm.body.bindings[local].is_mutable);
        }
        if let Some(property) = ctx.java_properties.get(&target) {
            return property.is_writable(ctx, target);
        }
        if let Some(Some((owner, member_index))) = ctx.in_progress.field_resolutions.get(target) {
            return is_var(ctx, *owner, *member_index);
        }
        match ctx.in_progress.path_resolutions.get(target)? {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => is_var(ctx, *owner, *member_index),
            _ => None,
        }
    }
}

/// Whether the member `member_index` of `owner` is a property or a field that
/// can be written; `None` for any other member.
fn is_var<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, member_index: u32) -> Option<bool> {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize)? {
            vlie_item_tree::MemberItem::Property(prop) => Some(prop.is_var),
            vlie_item_tree::MemberItem::Field(field) => {
                Some(!field.modifiers.contains(Modifiers::FINAL))
            }
            _ => None,
        };
    }
    let member = ctx.type_decl(owner).member(ctx.db, member_index)?;
    match member.kind {
        MemberDeclKind::Property { is_var, .. } => Some(is_var),
        MemberDeclKind::Field { .. } => Some(!member.modifiers.contains(Modifiers::FINAL)),
        _ => None,
    }
}

/// The assignment operator's name and the value operator's for `op`.
pub fn operator_names(op: BinaryOp) -> Option<(ConventionName, ConventionName)> {
    use ConventionName as C;
    Some(match op {
        BinaryOp::Add => (C::PlusAssign, C::Plus),
        BinaryOp::Sub => (C::MinusAssign, C::Minus),
        BinaryOp::Mul => (C::TimesAssign, C::Times),
        BinaryOp::Div => (C::DivAssign, C::Div),
        BinaryOp::Mod => (C::RemAssign, C::Rem),
        _ => return None,
    })
}

/// Whether the value operator's `result` can be assigned back to a target of
/// `target_ty`, preserving type arguments, nullability, and rigid type
/// parameters.
fn assignable<'db>(ctx: &InferenceContext<'db>, result: Type<'db>, target_ty: Type<'db>) -> bool {
    if matches!(result.kind(ctx.db), TypeKind::Error) {
        return false;
    }
    let mut checker = SubtypeChecker::with_rigid(
        ctx.db,
        ctx.view,
        vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx).clone(),
    );
    checker.is_assignable(result, target_ty)
}

/// The one operator that a compound assignment to a collection `target_ty`
/// can call, or `None` for any other type and operator:
/// `kotlin.collections` gives a mutable collection, a `java.util` one
/// included, `plusAssign` and `minusAssign`, and a read-only one `plus` and
/// `minus`. JVM signatures can't tell the two, since they erase both to the
/// same `java.util` interface.
fn built_in<'db>(
    ctx: &InferenceContext<'db>,
    target_ty: Type<'db>,
    op: BinaryOp,
) -> Option<CompoundAssignOperator> {
    use vlie_salsa::WellKnownType as W;

    if !matches!(op, BinaryOp::Add | BinaryOp::Sub)
        || target_ty.nullability(ctx.db) == Nullability::Nullable
    {
        return None;
    }
    let db = ctx.db;
    let well_known = |t: Type<'db>| match t.kind(db) {
        TypeKind::Applied { base, .. } => W::of(&base.fqn(db)),
        _ => None,
    };
    let mutable = |t: Type<'db>| {
        matches!(
            well_known(t),
            Some(
                W::KotlinMutableCollection
                    | W::KotlinMutableList
                    | W::KotlinMutableSet
                    | W::KotlinMutableMap
                    | W::JavaUtilCollection
                    | W::JavaUtilList
                    | W::JavaUtilSet
                    | W::JavaUtilMap
            )
        )
    };
    let read_only = |t: Type<'db>| {
        matches!(
            well_known(t),
            Some(W::KotlinCollection | W::KotlinList | W::KotlinSet | W::KotlinMap)
        )
    };
    if read_only(target_ty) {
        return Some(CompoundAssignOperator::Value);
    }
    let is_mutable = mutable(target_ty)
        || vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, target_ty)
            .iter()
            .any(|&sup| mutable(sup));
    is_mutable.then_some(CompoundAssignOperator::Assign)
}
