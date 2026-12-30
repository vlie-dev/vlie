// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin SAM constructor resolution and JDK `java.util.function.*`
//! flexibility-change return nullability checks (`K12017` / `K12001`), plus
//! shared lambda return expression collection.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, KotlinVersion};
use vlie_def::TypeRef;
use vlie_hir::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

/// Resolve a Kotlin SAM constructor call on an interface (`Supplier { ... }`,
/// `Supplier<String> { ... }`) and run the `K12017` / `K12001` flexibility-change
/// check for JDK `java.util.function.*` interfaces.
pub(crate) fn infer_sam_constructor_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    class: InferTy<'db>,
    type_args: &[TypeRef],
    args: &[ExprId<'db>],
) -> InferTy<'db> {
    let sam_class = if !type_args.is_empty() {
        let witnesses =
            crate::walk::explicit_type_arg_types(ctx, type_args, ctx.expr_position(expr_id));
        InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: witnesses
                    .into_iter()
                    .map(vlie_types::TypeArg::Invariant)
                    .collect(),
                outer: None,
            },
            Nullability::NotNull,
        ))
    } else if let Some(expected_ty) =
        ctx.current_expected()
            .cloned()
            .and_then(|ty| match ctx.table.shallow_resolve(ty) {
                InferTy::Resolved(t) => Some(t),
                _ => None,
            })
        && let TypeKind::Applied { base, args, outer } = expected_ty.kind(ctx.db)
        && *base == tid
        && !args.is_empty()
    {
        InferTy::Resolved(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: tid,
                args: args.clone(),
                outer: *outer,
            },
            Nullability::NotNull,
        ))
    } else {
        class
    };
    let sam_type_args = if type_args.is_empty() {
        SamTypeArgs::Inferred
    } else {
        SamTypeArgs::Explicit
    };
    check_sam_constructor_flexibility(ctx, tid, &sam_class, args, sam_type_args);
    if ctx.record_lowering_facts
        && let [arg] = args
        && let InferTy::Resolved(sam_ty) = sam_class
        && crate::lowering_facts::is_valid_sam_target(
            ctx.db,
            ctx.view,
            sam_ty,
            crate::subtype_checker::SamRule::Kotlin,
        )
    {
        ctx.functional_targets.insert(*arg, sam_ty);
        if let InferTy::Resolved(arg_ty) = ctx.expr_ty(*arg) {
            ctx.sam_conversions.insert(*arg, (arg_ty, sam_ty));
        }
    }
    sam_class
}

/// Whether a Java SAM constructor call wrote explicit type arguments or
/// inferred them from an expected type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SamTypeArgs {
    Explicit,
    Inferred,
}

/// Check a JDK functional interface SAM constructor call (such as
/// `val s: Supplier<String> = Supplier { maybe() }`) for `K12017`
/// (`TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES`) when
/// `ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces`
/// is disabled (language version `< 2.1` or explicit `-XXLanguage:-...`), and
/// for `K12001` when that feature is enabled.
///
/// Matches the reference kotlinc: applies to `java.util.function.*` JDK functional
/// interfaces where the SAM constructor's type arguments are inferred from an
/// expected type (or explicit in Kotlin `< 2.1`), and stays silent on
/// non-JDK Java interfaces and `java.util.concurrent.Callable`.
fn check_sam_constructor_flexibility<'db>(
    ctx: &mut InferenceContext<'db>,
    class: TypeId<'db>,
    constructed: &InferTy<'db>,
    args: &[ExprId<'db>],
    type_args: SamTypeArgs,
) {
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_common::Language::Java {
        return;
    }
    if !crate::walk::owner_is_java(ctx, class) {
        return;
    }
    if class.fqn_ref(db).package.as_str() != "java.util.function" {
        return;
    }
    let versions = vlie_salsa::resolve_target_versions(db, ctx.file);
    if type_args == SamTypeArgs::Explicit && versions.kotlin >= KotlinVersion::V2_1 {
        return;
    }
    let [lambda_expr] = args else {
        return;
    };
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[*lambda_expr] else {
        return;
    };
    let InferTy::Resolved(target) = ctx.table.shallow_resolve(constructed.clone()) else {
        return;
    };
    let Some((_, expected_ret)) = crate::walk::extract_sam_signature(target, ctx) else {
        return;
    };
    if expected_ret.has_error(db)
        || crate::kotlin_view::is_unit(db, ctx.view, expected_ret)
        || expected_ret.nullability(db) == Nullability::Nullable
    {
        return;
    }
    // These interfaces annotate no result, so kotlinc reads it as `T!` and
    // takes the declared type of a read under an unstable smart cast.
    let platform_ret = expected_ret.with_platform_occurrence(db);
    let expected_ret = crate::kotlin_view::non_null(db, ctx.view, expected_ret);
    let mut returned = Vec::new();
    collect_lambda_returned_exprs(&ctx.bwsm, body, &mut returned);
    let prohibit = versions.kotlin_feature_enabled(
        "ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces",
    );
    if !prohibit && !ctx.check_enabled(DiagnosticKind::KTypeMismatchWhenFlexibilityChanges) {
        return;
    }
    for ret_expr in returned {
        crate::walk::settle_for_target(ctx, ret_expr, platform_ret);
        let InferTy::Resolved(actual) = ctx.table.shallow_resolve(ctx.expr_ty(ret_expr)) else {
            continue;
        };
        if actual.has_error(db) {
            continue;
        }
        let mut checker = SubtypeChecker::new(db, ctx.view).with_sam_rule(ctx.sam_rule());
        if checker.is_subtype(actual, expected_ret) {
            continue;
        }
        // Only trigger when the mismatch is due to nullability (nullable actual
        // into non-null expected SAM return type).
        let actual_nn = crate::kotlin_view::non_null(db, ctx.view, actual);
        let mut nn_checker = SubtypeChecker::new(db, ctx.view).with_sam_rule(ctx.sam_rule());
        if !nn_checker.is_subtype(actual_nn, expected_ret) {
            continue;
        }
        let range = ctx.expr_diagnostic_range(ret_expr);
        if range.is_empty() {
            continue;
        }
        let printer = ctx.type_printer();
        let actual_str = printer.display_type(actual);
        let expected_str = printer.display_type(expected_ret);
        let kind = if prohibit {
            DiagnosticKind::KNullabilityMismatch
        } else {
            vlie_common::counters::record_check(
                DiagnosticKind::KTypeMismatchWhenFlexibilityChanges,
            );
            DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
        };
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(&actual_str), SmolStr::new(&expected_str)],
        ));
    }
}

/// Collect tail and labeled `return` value expressions of a lambda body
/// without recursing into nested lambdas.
pub(crate) fn collect_lambda_returned_exprs<'db>(
    bwsm: &vlie_hir::BodyWithSourceMap<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    let body = &bwsm.body;
    let mut stack = vec![(root, true)];
    while let Some((expr, is_tail)) = stack.pop() {
        match &body.exprs[expr] {
            Expr::Block { stmts, tail, .. } => {
                for &stmt_id in stmts {
                    if let vlie_hir::Stmt::Expr(e) = &body.stmts[stmt_id] {
                        stack.push((*e, false));
                    }
                }
                if let Some(t) = tail {
                    stack.push((*t, is_tail));
                }
            }
            Expr::If {
                then_branch,
                else_branch,
                ..
            } => {
                stack.push((*then_branch, is_tail));
                if let Some(el) = else_branch {
                    stack.push((*el, is_tail));
                }
            }
            Expr::Match { arms, .. } => {
                for arm in arms {
                    stack.push((arm.body, is_tail));
                }
            }
            Expr::Return {
                value: Some(v),
                target,
            } => {
                if target.is_some() || bwsm.source_map.unresolved_jump_label(&expr).is_some() {
                    out.push(*v);
                }
            }
            Expr::Lambda { .. } => {
                if is_tail {
                    out.push(expr);
                }
            }
            _ => {
                if is_tail {
                    out.push(expr);
                }
            }
        }
    }
}
