// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The assignment compiler plugin: in a compilation that configures it with
//! annotations, `x = v` is the call `x.assign(v)` when `x` is a `val`
//! property or a `final` Java field whose class, or a supertype of it,
//! carries one of them. A `var`, a local and a parameter keep their
//! assignment.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::MemberDeclKind;
use vlie_hir::{CompoundAssignOperator, Expr, ExprId};
use vlie_types::{InferTy, TypeKind};

use crate::context::InferenceContext;

use super::call::ReceiverCall;
use super::operator_call;
use super::operator_selection::{self, Inapplicable, Miss, Selection};
use super::setter_access;

const ASSIGN: &str = "assign";

/// Whether the body's compilation configures the plugin.
pub(super) fn is_configured(ctx: &InferenceContext<'_>) -> bool {
    vlie_salsa::kotlinc_options_of(ctx.db, ctx.func.file(ctx.db))
        .is_some_and(|options| options.assignment_annotations().next().is_some())
}

/// Whether the plugin turns the assignment to `target`, which is typed, into
/// a call.
pub(super) fn takes<'db>(ctx: &InferenceContext<'db>, target: ExprId<'db>) -> bool {
    let Some(options) = vlie_salsa::kotlinc_options_of(ctx.db, ctx.func.file(ctx.db)) else {
        return false;
    };
    let annotations: Vec<&str> = options.assignment_annotations().collect();
    if annotations.is_empty() {
        return false;
    }
    let target = written(ctx, target);
    if !is_val(ctx, target) {
        return false;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(target) else {
        return false;
    };
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    let mut seen = FxHashSet::default();
    let mut pending = vec![*base];
    while let Some(class) = pending.pop() {
        if !seen.insert(class) {
            continue;
        }
        let decl = vlie_def::type_decl_in(ctx.db, ctx.view, class);
        let annotated = annotations.iter().any(|name| {
            let (package, simple) = name.rsplit_once('.').unwrap_or(("", name));
            decl.class_file_annotations(ctx.db)
                .iter()
                .any(|annotation| annotation == name)
                || decl.annotations(ctx.db).iter().any(|annotation| {
                    crate::identity::names_annotation(
                        ctx.db,
                        class,
                        Some(class),
                        annotation,
                        package,
                        simple,
                    )
                })
        });
        if annotated {
            return true;
        }
        pending.extend(crate::supertypes::direct_supertypes(
            ctx.db, ctx.view, class,
        ));
    }
    false
}

/// `target` without the annotations and the safe call around it.
fn written<'db>(ctx: &InferenceContext<'db>, mut target: ExprId<'db>) -> ExprId<'db> {
    loop {
        target = match &ctx.bwsm.body.exprs[target] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => return target,
        };
    }
}

/// Whether `target` names a `val` property or a `final` field.
fn is_val<'db>(ctx: &InferenceContext<'db>, target: ExprId<'db>) -> bool {
    if let Some(property) = ctx.java_properties.get(&target) {
        return property.is_writable(ctx, target) == Some(false);
    }
    // An initializer names a primary constructor's property as a local.
    if let Some(binding) = ctx.resolve_local(target) {
        let body = &ctx.bwsm.body;
        return !body.bindings[binding].is_mutable
            && (body.is_property(binding) || body.constructor_properties.contains(&binding));
    }
    setter_access::written_member(ctx, target).is_some_and(|(owner, member_index)| {
        ctx.type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|member| {
                !matches!(member.kind, MemberDeclKind::EnumConstant { .. })
                    && setter_access::is_read_only(&member)
            })
    })
}

/// Type the assignment `expr_id` as the call of `assign` on `target` with
/// `value`, which has to return `Unit`.
pub(super) fn infer_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
) {
    // The property is read and never written.
    ctx.java_properties.remove(&written(ctx, target));
    let receiver = ctx.expr_ty(target);
    let args = [value];
    let arg_tys = operator_selection::argument_types(ctx, &args);
    let call = ReceiverCall {
        expr_id,
        method_name: ASSIGN,
        args: &args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: super::call::Pass::Final,
    };
    let selection = operator_selection::select_function(ctx, &call, target, &receiver);
    let function = match selection {
        Selection::Unique(function) => function,
        // An operator leaves its one member's arguments to the check of the
        // operand; the value of an assignment has no other check.
        Selection::Absent(Miss::Arguments(Inapplicable::OneMember)) => {
            if super::kotlin_call::kt_arguments_are_judged(ctx, &args, &arg_tys) {
                let range = operator_call::operator_range(ctx, expr_id);
                super::kotlin_call::report_kotlin_overload(
                    ctx,
                    DiagnosticKind::KInapplicableCandidate,
                    range,
                    ASSIGN,
                );
            }
            return;
        }
        selection => {
            operator_call::report_at_operator(ctx, &call, &receiver, &selection);
            return;
        }
    };
    // Flow analysis reads this: the assignment calls an assignment operator
    // and writes nothing.
    ctx.compound_assign_operators
        .insert(expr_id, CompoundAssignOperator::Assign);
    function.settle_arguments(ctx, &call);
    operator_call::record(ctx, expr_id, &function);
    let result = operator_call::result_type(ctx, &call, &receiver, *function);
    if operator_selection::is_unknown(ctx.db, &result) {
        return;
    }
    let result = super::overload::arg_type(ctx, &result);
    if !crate::kotlin_view::is_unit(ctx.db, ctx.view, result) {
        let range = operator_call::operator_range(ctx, expr_id);
        let found = ctx.type_printer().display_type(result);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            range,
            [SmolStr::new_static(ASSIGN), SmolStr::new(found)],
        ));
    }
}
