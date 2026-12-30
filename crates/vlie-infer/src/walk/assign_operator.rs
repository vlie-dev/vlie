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
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::{BinaryOp, CompoundAssignOperator, Expr, ExprId};
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::call::ReceiverCall;
use super::operator_call::{self, IndexedWrite, WriteKind};
use super::operator_report::{self, Reported};
use super::operator_selection::{self, Miss, Selected, Selection};

/// Record the operator the Kotlin compound assignment `expr_id`, `target op=
/// value`, selects. Nothing is recorded when neither operator applies or
/// kotlinc finds the two ambiguous, which are reported at the operator
/// unless the assignment is `reported` already, or when an operand's type is
/// unknown. Returns the type of the value that the value operator writes.
pub(super) fn record_kotlin_compound_assignment<'db>(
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
    let assignment = Assignment {
        expr_id,
        target,
        receiver: ctx.expr_ty(target),
        args: [value],
        arg_tys: operator_selection::argument_types(ctx, &[value]),
        op,
    };
    if operator_selection::is_unknown(ctx.db, &assignment.receiver) {
        return None;
    }
    let diagnostics = ctx.in_progress.diagnostics.len();
    let stored =
        if operator_call::is_built_in(ctx, value_name, &assignment.receiver, &assignment.args) {
            operator_call::settle_built_in_operands(
                ctx,
                value_name,
                &assignment.receiver,
                &assignment.args,
            );
            Some(assignment.take_built_in(ctx))
        } else {
            assignment.take_declared(ctx, assign_name, value_name)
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
            pass: super::call::Pass::Final,
        }
    }

    /// Take the value operator that a built-in class declares for both
    /// operands, whose result the walk types itself.
    fn take_built_in(&self, ctx: &mut InferenceContext<'db>) -> InferTy<'db> {
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Value);
        let value = ctx.expr_ty(self.args[0]);
        let stored = super::flow::binary_op_combine(
            ctx,
            self.expr_id,
            self.receiver.clone(),
            value,
            self.op,
        );
        self.write_back(ctx, stored.clone());
        stored
    }

    /// The type of the values the target can hold, a local variable's
    /// declared one whatever its smart cast.
    fn written_type(&self, ctx: &InferenceContext<'db>) -> Type<'db> {
        ctx.resolve_local(self.target)
            .and_then(|local| ctx.binding_types.get(&local))
            .map_or_else(
                || super::overload::arg_type(ctx, &self.receiver),
                |ty| super::overload::arg_type(ctx, ty),
            )
    }

    /// Take the assignment operator `assign_name` or the value operator
    /// `value_name`, as the functions the two select and the target decide.
    /// Returns the type of the value that the value operator writes.
    fn take_declared(
        &self,
        ctx: &mut InferenceContext<'db>,
        assign_name: ConventionName,
        value_name: ConventionName,
    ) -> Option<InferTy<'db>> {
        let (assign_call, value_call) = (self.call(assign_name), self.call(value_name));
        let target_ty = super::overload::arg_type(ctx, &self.receiver);
        let only = built_in(ctx, target_ty, self.op);
        let select = |name: &ReceiverCall<'_, 'db>| {
            operator_selection::select(ctx, name, self.target, &self.receiver)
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
                self.take_applicable(ctx, *assign, assign_name, *value, &value_call);
            }
            (Some(Selection::Unique(function)), _) => {
                self.take_assign(ctx, *function, assign_name);
            }
            (_, Some(Selection::Unique(function))) => {
                if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, self.target) {
                    super::pcla::report_stub_receiver(ctx, range);
                }
                let function = function
                    .settle_update_receiver(ctx, &value_call, self.target)
                    .unwrap_or(function);
                let receiver = ctx.expr_ty(self.target);
                operator_call::record(ctx, self.expr_id, &function);
                let stored = operator_call::result_type(ctx, &value_call, &receiver, *function);
                if assignable(
                    ctx,
                    super::overload::arg_type(ctx, &stored),
                    self.written_type(ctx),
                ) {
                    return Some(self.take_value(ctx, stored));
                }
                ctx.operator_resolutions.remove(&self.expr_id);
            }
            // kotlinc reports the assignment operator unless only the value
            // operator's name resolves.
            (Some(assign), value) => {
                let unresolved = |call: &ReceiverCall<'_, 'db>, missed: &Selection<'db>| {
                    operator_report::is_unresolved(ctx, call, target_ty, missed)
                };
                let (call, missed) = match &value {
                    Some(value)
                        if unresolved(&assign_call, &assign) && !unresolved(&value_call, value) =>
                    {
                        (&value_call, value)
                    }
                    _ => (&assign_call, &assign),
                };
                operator_call::report_at_operator(ctx, call, &self.receiver, missed);
            }
            (None, Some(value)) => {
                operator_call::report_at_operator(ctx, &value_call, &self.receiver, &value);
            }
            (None, None) => {}
        }
        None
    }

    /// Take one of the operators `assign` and `value`, which both apply.
    fn take_applicable(
        &self,
        ctx: &mut InferenceContext<'db>,
        assign: Selected<'db>,
        assign_name: ConventionName,
        value: Selected<'db>,
        value_call: &ReceiverCall<'_, 'db>,
    ) {
        let stored = operator_call::result_type(ctx, value_call, &self.receiver, value);
        let written = self.written_type(ctx);
        if !assignable(ctx, super::overload::arg_type(ctx, &stored), written) {
            self.take_assign(ctx, assign, assign_name);
            return;
        }
        match self.reassignable(ctx, stored) {
            Some(false) => self.take_assign(ctx, assign, assign_name),
            Some(true) => {
                let range = operator_call::operator_range(ctx, self.expr_id);
                super::kotlin_call::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KOverloadResolutionAmbiguity,
                    range,
                    &format!("{}=", super::flow::binary_symbol(self.op)),
                );
            }
            None => {}
        }
    }

    fn take_assign(
        &self,
        ctx: &mut InferenceContext<'db>,
        function: Selected<'db>,
        assign_name: ConventionName,
    ) {
        if let Some(range) = super::pcla::unfixed_explicit_receiver(ctx, self.target) {
            super::pcla::report_stub_receiver(ctx, range);
        }
        let base = function.settle_update_receiver(ctx, &self.call(assign_name), self.target);
        let function = base.map_or(function, |base| *base);
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Assign);
        function.settle_arguments(ctx, &self.call(assign_name));
        operator_call::record(ctx, self.expr_id, &function);
        if let Some(resolved) = function.resolved_name() {
            let receiver = ctx.expr_ty(self.target);
            crate::java_nullability::check_enhanced_dispatch_receiver(
                ctx,
                self.expr_id,
                self.target,
                &receiver,
                &crate::java_nullability::SelectedReceiverTarget {
                    resolved,
                    member_name: assign_name.as_str(),
                    arity: 1,
                    is_property: false,
                },
            );
        }
        let call = self.call(assign_name);
        let java = operator_selection::is_java_method(ctx, &function);
        let result = operator_call::result_type(ctx, &call, &self.receiver, function);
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
        if operator_selection::is_unknown(ctx.db, result) {
            return;
        }
        let result = super::overload::arg_type(ctx, result);
        let range = operator_call::operator_range(ctx, self.expr_id);
        if range.is_empty() || crate::kotlin_view::is_unit(ctx.db, ctx.view, result) {
            return;
        }
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new(assign_name.as_str()), SmolStr::new(found)],
        ));
        if java {
            super::kotlin_call::report_kotlin_overload(
                ctx,
                DiagnosticKind::KOperatorModifierRequired,
                range,
                assign_name.as_str(),
            );
        }
    }

    /// Take the value operator, whose result, of type `stored`, the
    /// assignment writes to its target.
    fn take_value(&self, ctx: &mut InferenceContext<'db>, stored: InferTy<'db>) -> InferTy<'db> {
        ctx.compound_assign_operators
            .insert(self.expr_id, CompoundAssignOperator::Value);
        self.write_back(ctx, stored.clone());
        stored
    }

    /// Resolve the `set` that `a[i] op= v` stores the value operator's
    /// result, of type `stored`, with. Without one kotlinc finds no `op=`.
    fn write_back(&self, ctx: &mut InferenceContext<'db>, stored: InferTy<'db>) {
        if let Some(write) = IndexedWrite::of(ctx, self.target, self.expr_id, stored) {
            let selection = match write.select(ctx) {
                Selection::Absent(Miss::Arguments(_)) => Selection::Absent(Miss::Receiver),
                selection => selection,
            };
            let at = Reported::at(operator_call::operator_range(ctx, self.expr_id));
            write.settle(ctx, selection, at, WriteKind::WriteBack, None);
        }
    }

    /// Whether a value of type `stored` can be written to the target: a
    /// `var`, an array's element or an index expression whose `set` takes
    /// the value. `None` when the target's declaration isn't known.
    fn reassignable(&self, ctx: &InferenceContext<'db>, stored: InferTy<'db>) -> Option<bool> {
        let mut target = self.target;
        loop {
            target = match &ctx.bwsm.body.exprs[target] {
                Expr::Annotated { expr, .. } => *expr,
                Expr::SafeCall { call, .. } => *call,
                _ => break,
            };
        }
        if operator_call::index_target(ctx, target).is_some() {
            let Some(write) = IndexedWrite::of(ctx, target, self.expr_id, stored) else {
                return Some(true);
            };
            return match write.select(ctx) {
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
    let member = ctx.type_decl(owner).member(ctx.db, member_index)?;
    match member.kind {
        MemberDeclKind::Property { is_var, .. } => Some(is_var),
        MemberDeclKind::Field { .. } => Some(!member.modifiers.contains(Modifiers::FINAL)),
        _ => None,
    }
}

/// The assignment operator's name and the value operator's for `op`.
pub(super) fn operator_names(op: BinaryOp) -> Option<(ConventionName, ConventionName)> {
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
/// `target_ty`, compared by class: `list += x` on a `MutableList` can't take
/// `plus`, which returns a read-only `List`. A result that names no class is
/// never ruled out.
fn assignable<'db>(ctx: &InferenceContext<'db>, result: Type<'db>, target_ty: Type<'db>) -> bool {
    let (TypeKind::Applied { base, .. }, TypeKind::Applied { base: target, .. }) =
        (result.kind(ctx.db), target_ty.kind(ctx.db))
    else {
        return !matches!(result.kind(ctx.db), TypeKind::Error | TypeKind::Unit);
    };
    let class = |base| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    SubtypeChecker::new(ctx.db, ctx.view).is_subtype(class(*base), class(*target))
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

    if !matches!(op, BinaryOp::Add | BinaryOp::Sub) {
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
        || crate::supertypes::parameterized_supertypes(db, ctx.view, target_ty)
            .iter()
            .any(|&sup| mutable(sup));
    is_mutable.then_some(CompoundAssignOperator::Assign)
}
