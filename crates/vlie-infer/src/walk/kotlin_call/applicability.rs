// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Argument applicability checks for a single [`KotlinCandidate`], including
//! callable-reference probing (direct vs. adapted) and nested-call solving.

use vlie_hir::ExprId;
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;
use crate::walk::callable_ref::{self, CallableRefFit};
use crate::walk::overload::{candidate_generics, lambda_arity_fits};
use crate::walk::solve::{self, Problem};

use super::candidate::KotlinCandidate;

impl<'db> KotlinCandidate<'db> {
    /// Whether this candidate's mapped parameters accept `args` (with HIR
    /// expressions `expressions`), recording `adapted_callable_refs` when a
    /// callable-reference argument fits only through adaptation.
    pub(super) fn applies(
        &mut self,
        ctx: &InferenceContext<'db>,
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool {
        let Some(params) = &self.effective_params else {
            return false;
        };
        if !self.signature.type_args_fit() {
            return false;
        }
        let generics = candidate_generics(ctx, &self.signature);
        let mut rigid = SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            crate::walk::resolve::rigid_type_param_owners(ctx).clone(),
        );
        let mut lenient = SubtypeChecker::new(ctx.db, ctx.view);
        let mut open = Vec::new();
        let mut joined = Vec::new();
        for (index, (&param, &arg)) in params.iter().zip(args).enumerate() {
            let expr = expressions.get(index).copied();
            let is_method_ref = expr.is_some_and(|e| {
                matches!(ctx.bwsm.body.exprs[e], vlie_hir::Expr::MethodRef { .. })
            });
            if !is_method_ref
                && (!lambda_arity_fits(ctx, param, arg) || is_no_function_for(ctx, arg, param))
            {
                return false;
            }
            if generics
                .as_ref()
                .is_some_and(|(owner, _)| param.mentions_type_param_of(ctx.db, *owner))
            {
                let Some(actual) = check_generic_arg(
                    ctx,
                    expr,
                    is_method_ref,
                    param,
                    arg,
                    open.len(),
                    &mut joined,
                    &mut self.adapted_callable_refs,
                ) else {
                    return false;
                };
                open.push((param, actual));
                continue;
            }
            if !check_concrete_arg(
                ctx,
                expr,
                is_method_ref,
                param,
                arg,
                &mut rigid,
                &mut lenient,
                &mut self.adapted_callable_refs,
            ) {
                return false;
            }
        }
        self.check_open_generics(ctx, generics, open, &joined)
    }

    fn check_open_generics(
        &self,
        ctx: &InferenceContext<'db>,
        generics: Option<(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        mut open: Vec<(Type<'db>, Type<'db>)>,
        joined: &[solve::Joined<'db>],
    ) -> bool {
        let Some((owner, declared_bounds)) = generics else {
            return true;
        };
        if open.is_empty() {
            return true;
        }
        if !self.extension_receiver_has_error
            && let (Some(ext_recv), Some(called_on)) =
                (self.extension_receiver, self.signature.called_on)
            && !called_on.has_error(ctx.db)
            && ext_recv.mentions_type_param_of(ctx.db, owner)
        {
            open.push((ext_recv, called_on));
        }
        !solve::solve_for_kotlin_applicability(
            ctx,
            &Problem {
                owner,
                declared_bounds,
                pairs: open,
                return_target: None,
                lower: Vec::new(),
                exact: Vec::new(),
                mode: crate::infer::CompletionMode::Kotlin(
                    crate::infer::KotlinCompletionMode::Partial,
                ),
                exceptions: Default::default(),
            },
            joined,
            self.signature.result.probe(),
        )
        .inconsistent
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "checks one open generic formal parameter against its argument expression"
)]
fn check_generic_arg<'db>(
    ctx: &InferenceContext<'db>,
    expr: Option<ExprId<'db>>,
    is_method_ref: bool,
    param: Type<'db>,
    arg: Type<'db>,
    pair_index: usize,
    joined: &mut Vec<solve::Joined<'db>>,
    adapted_callable_refs: &mut bool,
) -> Option<Type<'db>> {
    if let Some(expr) = expr
        && let Some(kind) = super::joint_argument(ctx, expr, param)
    {
        joined.push(solve::Joined {
            pair: pair_index,
            kind,
        });
    }
    let Some(expr) = expr.filter(|_| is_method_ref) else {
        return Some(arg);
    };
    match callable_ref::check_against_target(ctx, expr, param) {
        CallableRefFit::Inapplicable => None,
        CallableRefFit::Adapted(ty) => {
            *adapted_callable_refs = true;
            Some(ty)
        }
        CallableRefFit::Direct(ty) => {
            if arg.has_error(ctx.db) {
                Some(ty)
            } else {
                Some(callable_ref::reflected_type_for_target(
                    ctx, expr, param, arg,
                ))
            }
        }
        CallableRefFit::Unknown => Some(callable_ref::reflected_type_for_target(
            ctx, expr, param, arg,
        )),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "checks one concrete formal parameter using shared subtype checkers"
)]
fn check_concrete_arg<'db>(
    ctx: &InferenceContext<'db>,
    expr: Option<ExprId<'db>>,
    is_method_ref: bool,
    param: Type<'db>,
    arg: Type<'db>,
    rigid: &mut SubtypeChecker<'db>,
    lenient: &mut SubtypeChecker<'db>,
    adapted_callable_refs: &mut bool,
) -> bool {
    if let Some(expr) = expr
        && is_method_ref
    {
        match callable_ref::check_against_target(ctx, expr, param) {
            CallableRefFit::Direct(_) => return true,
            CallableRefFit::Adapted(_) => {
                *adapted_callable_refs = true;
                return true;
            }
            CallableRefFit::Inapplicable => return false,
            CallableRefFit::Unknown => {}
        }
    }
    if let Some(nested) = expr.and_then(|e| ctx.nested_calls.get(&e)) {
        return !solve::solve_joint(
            ctx,
            &Problem {
                owner: nested.owner,
                declared_bounds: nested.declared_bounds.clone(),
                pairs: nested.pairs.clone(),
                return_target: Some((nested.ret, param)),
                lower: nested.lower.clone(),
                exact: nested.exact.clone(),
                mode: crate::infer::CompletionMode::Kotlin(
                    crate::infer::KotlinCompletionMode::Full,
                ),
                exceptions: Default::default(),
            },
            &nested.joined,
            solve::Retry::Never,
        )
        .inconsistent;
    }
    let checker = if matches!(arg.kind(ctx.db), TypeKind::TypeParam { .. }) {
        lenient
    } else {
        rigid
    };
    let actual = match expr {
        Some(expr) if is_method_ref => {
            callable_ref::reflected_type_for_target(ctx, expr, param, arg)
        }
        _ => arg,
    };
    checker.is_assignable(actual, param)
}

/// Whether `ty` is known to be no function where the Kotlin parameter type
/// `param` is a function type, which only a function's value meets. A
/// library class counts only when it is a Kotlin builtin, since another one
/// may implement a function type the walk can't read.
pub(super) fn is_no_function_for<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    param: Type<'db>,
) -> bool {
    if !matches!(param.kind(ctx.db), TypeKind::Function { .. }) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::Applied { .. }
            if crate::kotlin_view::primitive_of(ctx.db, ty).is_some()
                || crate::kotlin_view::is_unit(ctx.db, ctx.view, ty)
                || crate::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some() =>
        {
            true
        }
        TypeKind::IntegerLiteral(_) => true,
        TypeKind::TypeParam { .. } => crate::walk::receivers::member_classes(ctx, ty)
            .into_iter()
            .all(|bound| is_no_function_for(ctx, bound, param)),
        TypeKind::Applied { .. } => {
            // A function type and its parameterized FunctionN class have
            // the same callable shape, including when reached as a bound.
            let has_function_class = crate::subtype_checker::function_class(
                ctx.db, ctx.view, param,
            )
            .is_some_and(|class| {
                matches!(class.kind(ctx.db), TypeKind::Applied { base, .. }
                        if crate::walk::receivers::class_with_members_of(ctx, ty, *base).is_some())
            });
            !has_function_class && crate::walk::resolve::member_closure_complete(ctx, ty)
        }
        _ => false,
    }
}
