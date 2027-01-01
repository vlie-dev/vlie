// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A Java argument typed apart from the call it is for.

use std::borrow::Cow;

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::constant::Operand;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::expr::infer_expr;
use vlie_inference_context::context::{Expected, InferenceContext};
use vlie_inference_diagnostics::argument_exceptions;
use vlie_inference_invocation_checks::assignment_and_nullability_checks::check_java_assignment;
use vlie_inference_invocation_checks::functional_argument_checks::check_java_lambda_congruence;
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_inference_overload_applicability::callable_reference_signatures::reference_site;
use vlie_inference_overload_applicability::functional_descriptors::check_java_functional_exprs;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_inference_type_attribution::operand_attribution::java_operand;

/// Walk the expression that is the whole body as an argument for a parameter
/// of the type `parameter`, and report what is wrong with it. The answer is
/// the checked exceptions that its evaluation can throw, or `None` where some
/// call in it doesn't say.
pub fn walk_java_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    parameter: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let value = ctx.bwsm.body.body_expr?;
    let target = InferTy::Resolved(parameter);
    ctx.push_expected(Expected::Type(target.clone()));
    let inferred = infer_expr(ctx, value);
    ctx.pop_expected();
    check_java_assignment(ctx, value, &inferred, &target);
    report_narrowed(ctx, value, parameter);
    // No overload but the one with `parameter` competes for the argument.
    if matches!(ctx.bwsm.body.exprs[value], Expr::Lambda { .. }) {
        ctx.lone_candidate_lambdas.insert(value);
    }
    check_java_lambda_congruence(ctx);
    check_java_functional_exprs(ctx);
    vlie_inference_diagnostics::check_unexpected_type(ctx);
    vlie_inference_diagnostics::check_final_field_assignments(ctx);
    settle_references(ctx);
    argument_exceptions(ctx)
}

/// Leaves a method reference without a resolution where its function type
/// gives it no compile-time declaration (JLS 15.13.1). Inference types such a
/// one by a method that only resembles it.
fn settle_references<'db>(ctx: &mut InferenceContext<'db>) {
    let targets: Vec<_> = ctx
        .functional_targets
        .iter()
        .map(|(&id, &ty)| (id, ty))
        .collect();
    for (id, target) in targets {
        let Expr::MethodRef { method_name, .. } = &ctx.bwsm.body.exprs[id] else {
            continue;
        };
        let name = method_name.clone();
        let Some((params, _)) = extract_sam_signature(target, ctx) else {
            continue;
        };
        let Some(site) = reference_site(ctx, id).map(Cow::into_owned) else {
            continue;
        };
        if site.declaration(ctx, &params).found().is_some() {
            continue;
        }
        ctx.in_progress.method_ref_resolutions.remove(id);
        // A default constructor is no member, and takes nothing.
        if name == "new" && site.candidates.is_empty() && !params.is_empty() {
            let class = ctx.type_printer().display_type(site.qualifier);
            let range = ctx.expr_diagnostic_range(id);
            ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::MethodReferenceNotApplicable,
                range,
                [name, SmolStr::new(class)],
            ));
        }
    }
}

/// Reports each value that an assignment to `parameter` narrows because it is
/// a constant that fits, which an argument isn't (JLS 5.2, 5.3).
fn report_narrowed<'db>(ctx: &mut InferenceContext<'db>, value: ExprId<'db>, parameter: Type<'db>) {
    use PrimitiveType::{Byte, Char, Short};
    let Some(Operand::Primitive(to) | Operand::Boxed(to)) =
        java_operand(ctx.db, &InferTy::Resolved(parameter))
    else {
        return;
    };
    if !matches!(to, Byte | Short | Char) {
        return;
    }
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        let ty = ctx.expr_ty(value);
        let from = match java_operand(ctx.db, &ty) {
            _ if ty == InferTy::IntLiteral => PrimitiveType::Int,
            Some(Operand::Primitive(from)) => from,
            // The operands of a conditional of no primitive type convert
            // one by one (JLS 15.25.3).
            _ => {
                if let Expr::If {
                    then_branch,
                    else_branch: Some(other),
                    ..
                } = ctx.bwsm.body.exprs[value]
                {
                    pending.extend([then_branch, other]);
                }
                continue;
            }
        };
        let boxes = !matches!(parameter.kind(ctx.db), TypeKind::Primitive(_));
        if from == to || !boxes && (from, to) == (Byte, Short) {
            continue;
        }
        let printer = ctx.type_printer();
        let found = printer.display_type(Type::new(
            ctx.db,
            TypeKind::Primitive(from),
            Nullability::NotNull,
        ));
        let want = printer.display_type(parameter);
        let range = ctx.expr_diagnostic_range(value);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::LossyConversion,
            range,
            [found.into(), want.into()],
        ));
    }
}
