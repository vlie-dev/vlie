// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin SAM constructor resolution and JDK `java.util.function.*`
//! flexibility-change return nullability checks (`K12017` / `K12001`), plus
//! shared lambda return expression collection.

use smol_str::SmolStr;
use vlie_core::{KotlinVersion, KotlincChange};
use vlie_def::TypeRef;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use vlie_infer_ctx::context::InferenceContext;
use vlie_ty_subtype::SubtypeChecker;

/// Resolve a Kotlin SAM constructor call on an interface (`Supplier { ... }`,
/// `Supplier<String> { ... }`) and run the `K12017` / `K12001` flexibility-change
/// check for JDK `java.util.function.*` interfaces.
pub fn infer_sam_constructor_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    class: InferTy<'db>,
    type_args: &[TypeRef],
    args: &[ExprId<'db>],
) -> InferTy<'db> {
    let expected_class = if type_args.is_empty() {
        ctx.current_expected()
            .cloned()
            .and_then(|ty| match ctx.table.shallow_resolve(ty) {
                InferTy::Resolved(t) => Some(t),
                _ => None,
            })
            .filter(|ty| {
                matches!(
                    ty.kind(ctx.db),
                    TypeKind::Applied { base, args, .. } if *base == tid && !args.is_empty()
                )
            })
            .map(|ty| InferTy::Resolved(ty.with_top_nullability(ctx.db, Nullability::NotNull)))
    } else {
        None
    };
    let mut sam_class = if !type_args.is_empty() {
        let witnesses = vlie_infer_java_call::overload::explicit_type_arg_types(
            ctx,
            type_args,
            ctx.expr_position(expr_id),
        );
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
    } else if matches!(
        class,
        InferTy::Resolved(class)
            if matches!(class.kind(ctx.db), TypeKind::Applied { base, args, .. }
                if *base == tid && !args.is_empty())
    ) {
        // A result already solved from the argument takes precedence over
        // a contextual type to which the function may not be convertible.
        class
    } else {
        expected_class.clone().unwrap_or(class)
    };
    let sam_type_args = if type_args.is_empty() {
        SamTypeArgs::Inferred
    } else {
        SamTypeArgs::Explicit
    };
    // A SAM constructor lambda is still checked against the result nullability
    // promised by its written or contextual type, even if recovery inferred
    // a different result from the lambda itself.
    let nullability_target = expected_class.as_ref().unwrap_or(&sam_class);
    if check_sam_constructor_flexibility(ctx, tid, nullability_target, args, sam_type_args)
        && let Some(expected) = expected_class
    {
        // The contextual SAM's return violation has its own diagnostic.
        // Recover with the contextual instantiation for that constructor.
        sam_class = expected;
    }
    if ctx.record_lowering_facts
        && let [arg] = args
        && let InferTy::Resolved(sam_ty) = sam_class
        && matches!(
            sam_ty.kind(ctx.db),
            TypeKind::Applied { base, .. }
                if matches!(
                    vlie_ty_members::functional::functional_shape(
                        ctx.db,
                        ctx.view,
                        *base,
                        ctx.sam_rule(),
                    ),
                    Some(vlie_ty_members::functional::FunctionalShape::Functional { .. })
                )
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
) -> bool {
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_core::Language::Java {
        return false;
    }
    if !vlie_infer_ctx::utils::owner_is_java(ctx, class) {
        return false;
    }
    if class.fqn_ref(db).package.as_str() != "java.util.function" {
        return false;
    }
    let versions = vlie_salsa::resolve_target_versions(db, ctx.file);
    if type_args == SamTypeArgs::Explicit && versions.kotlin >= KotlinVersion::V2_1 {
        return false;
    }
    let [lambda_expr] = args else {
        return false;
    };
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[*lambda_expr] else {
        return false;
    };
    let InferTy::Resolved(target) = ctx.table.shallow_resolve(constructed.clone()) else {
        return false;
    };
    let Some((_, expected_ret)) = vlie_infer_resolve::func::extract_sam_signature(target, ctx)
    else {
        return false;
    };
    if vlie_infer_solver::contains_unresolved_type(db, expected_ret)
        || vlie_ty_base::kotlin_view::is_unit(db, ctx.view, expected_ret)
        || vlie_ty_hierarchy::kotlin_nullability::holds_null(db, ctx.view, expected_ret)
    {
        // A Kotlin type variable can admit null through its declared bounds
        // without a written `?`. A SAM whose result is such a variable does
        // not promise a definitely non-null result.
        return false;
    }
    // These interfaces annotate no result, so kotlinc reads it as `T!` and
    // takes the declared type of a read under an unstable smart cast.
    let platform_ret = expected_ret.with_platform_occurrence(db);
    let expected_ret = vlie_ty_hierarchy::kotlin_nullability::non_null(db, ctx.view, expected_ret);
    let mut returned = Vec::new();
    collect_lambda_returned_exprs(ctx, *lambda_expr, body, &mut returned);
    let prohibit = versions.kotlin_feature_enabled(
        "ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces",
    );
    let report_kind = if prohibit {
        DiagnosticKind::KNullabilityMismatch
    } else {
        DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
    };
    let report = (prohibit || versions.kotlinc_has(KotlincChange::SamConstructorResult))
        && ctx.check_enabled(report_kind);
    let mut mismatch = false;
    for ret_expr in returned {
        crate::unstable_smartcast::settle_for_target(ctx, ret_expr, platform_ret);
        let InferTy::Resolved(actual) = ctx.table.shallow_resolve(ctx.expr_ty(ret_expr)) else {
            continue;
        };
        if vlie_infer_solver::contains_unresolved_type(db, actual) {
            continue;
        }
        // An unannotated Java result may be used at its non-null platform
        // bound in the lambda, unlike an explicitly nullable Kotlin value.
        let mut checker = SubtypeChecker::new(db, ctx.view)
            .with_sam_rule(ctx.sam_rule())
            .with_flexible_platform();
        if checker.is_subtype(actual, expected_ret) {
            continue;
        }
        // Only trigger when the mismatch is due to nullability (nullable actual
        // into non-null expected SAM return type).
        let actual_nn = vlie_ty_hierarchy::kotlin_nullability::non_null(db, ctx.view, actual);
        let mut nn_checker = SubtypeChecker::new(db, ctx.view).with_sam_rule(ctx.sam_rule());
        if !nn_checker.is_subtype(actual_nn, expected_ret) {
            continue;
        }
        mismatch = true;
        if !report {
            continue;
        }
        let range = ctx.expr_diagnostic_range(ret_expr);
        if range.is_empty() {
            continue;
        }
        let printer = ctx.type_printer();
        let actual_str = printer.display_type(actual);
        let expected_str = printer.display_type(expected_ret);
        vlie_runtime::counters::record_check(report_kind);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            report_kind,
            range,
            [SmolStr::new(&actual_str), SmolStr::new(&expected_str)],
        ));
    }
    mismatch
}

/// Collect tail and labeled `return` value expressions of `lambda`'s body
/// without recursing into nested lambdas, ignoring non-local returns targeting
/// an outer callable. Children are pushed onto the work stack in reverse so
/// returned expressions stay in source order.
pub fn collect_lambda_returned_exprs<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    let bwsm = &ctx.bwsm;
    let body = &bwsm.body;
    let scope = bwsm.kotlin_return_scope(lambda, ctx.implicit_lambda_labels.get(&lambda));
    let mut stack = vec![(root, true)];
    while let Some((expr, is_tail)) = stack.pop() {
        match &body.exprs[expr] {
            Expr::Block { stmts, tail, .. } => {
                if let Some(t) = tail {
                    stack.push((*t, is_tail));
                }
                for &stmt_id in stmts.iter().rev() {
                    match &body.stmts[stmt_id] {
                        vlie_hir::Stmt::Expr(e) => stack.push((*e, false)),
                        vlie_hir::Stmt::Let {
                            initializer,
                            delegate,
                            ..
                        } => {
                            if let Some(d) = delegate {
                                stack.push((*d, false));
                            }
                            if let Some(init) = initializer {
                                stack.push((*init, false));
                            }
                        }
                    }
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if let Some(el) = else_branch {
                    stack.push((*el, is_tail));
                }
                stack.push((*then_branch, is_tail));
                stack.push((*condition, false));
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                for arm in arms.iter().rev() {
                    stack.push((arm.body, is_tail));
                    if let Some(guard) = arm.guard {
                        stack.push((guard, false));
                    }
                }
                stack.push((*scrutinee, false));
            }
            Expr::Try {
                body: try_body,
                catches,
                finally,
                ..
            } => {
                if is_tail {
                    out.push(expr);
                }
                if let Some(fin) = finally {
                    stack.push((*fin, false));
                }
                for catch in catches.iter().rev() {
                    stack.push((catch.body, false));
                }
                stack.push((*try_body, false));
            }
            Expr::Elvis {
                expr: lhs,
                fallback,
            } => {
                if is_tail {
                    out.push(expr);
                }
                stack.push((*fallback, false));
                stack.push((*lhs, false));
            }
            Expr::Loop {
                body: loop_body,
                step,
                ..
            } => {
                if let Some(s) = step {
                    stack.push((*s, false));
                }
                stack.push((*loop_body, false));
            }
            Expr::Annotated { expr: inner, .. } => {
                stack.push((*inner, is_tail));
            }
            Expr::Return { value: Some(v), .. } => {
                if bwsm.returned_scope(expr, std::iter::once(&scope)).is_some() {
                    out.push(*v);
                } else {
                    stack.push((*v, false));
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
