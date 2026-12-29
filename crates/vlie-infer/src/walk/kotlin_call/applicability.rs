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

use super::selection::KotlinCandidate;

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
        let mut deferred_refs = Vec::new();
        for (index, (&param, &arg)) in params.iter().zip(args).enumerate() {
            let expr = expressions.get(index).copied();
            let is_method_ref = expr.is_some_and(|e| {
                matches!(ctx.bwsm.body.exprs[e], vlie_hir::Expr::MethodRef { .. })
            });
            if !is_method_ref && !lambda_arity_fits(ctx, param, arg) {
                return false;
            }
            if generics
                .as_ref()
                .is_some_and(|(owner, _)| param.mentions_type_param_of(ctx.db, *owner))
            {
                if let Some(expr) = expr.filter(|_| is_method_ref) {
                    deferred_refs.push((expr, param, arg));
                    continue;
                }
                if let Some(expr) = expr
                    && let Some(kind) = super::joint_argument(ctx, expr, param)
                {
                    joined.push(solve::Joined {
                        pair: open.len(),
                        kind,
                    });
                }
                open.push((param, arg));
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
        if let Some((owner, _)) = &generics
            && !self.extension_receiver_has_error
            && let (Some(ext_recv), Some(called_on)) =
                (self.extension_receiver, self.signature.called_on)
            && !called_on.has_error(ctx.db)
            && ext_recv.mentions_type_param_of(ctx.db, *owner)
        {
            open.push((ext_recv, called_on));
        }
        if !deferred_refs.is_empty() {
            let partial_args = if let Some((owner, declared_bounds)) = &generics
                && !open.is_empty()
            {
                let sol = solve::solve_for_kotlin_applicability(
                    ctx,
                    &Problem {
                        owner: *owner,
                        declared_bounds: declared_bounds.clone(),
                        pairs: open.clone(),
                        return_target: None,
                        lower: Vec::new(),
                        exact: Vec::new(),
                        mode: crate::infer::CompletionMode::Kotlin(
                            crate::infer::KotlinCompletionMode::Partial,
                        ),
                        exceptions: Default::default(),
                    },
                    &joined,
                    self.signature.result.probe(),
                );
                if sol.inconsistent {
                    self.violates_declared_bound = sol.violates_declared_bound;
                    return false;
                }
                let args: Vec<Type<'db>> = (0..declared_bounds.len())
                    .map(|i| {
                        sol.types
                            .get(i)
                            .and_then(|&ty| ty)
                            .filter(|ty| !ty.has_error(ctx.db))
                            .unwrap_or_else(|| {
                                Type::new(
                                    ctx.db,
                                    TypeKind::TypeParam {
                                        owner: *owner,
                                        index: i as u16,
                                    },
                                    vlie_types::Nullability::NotNull,
                                )
                            })
                    })
                    .collect();
                Some((*owner, args))
            } else {
                None
            };
            for (expr, param, arg) in deferred_refs {
                let probe_param = match &partial_args {
                    Some((owner, solved)) => {
                        substitute_callable_inputs(ctx, *owner, param, solved)
                    }
                    None => param,
                };
                let Some(actual) = check_generic_method_ref(
                    ctx,
                    expr,
                    probe_param,
                    arg,
                    &mut self.adapted_callable_refs,
                ) else {
                    return false;
                };
                open.push((param, actual));
            }
        }
        self.check_open_generics(ctx, generics, open, &joined)
    }

    fn check_open_generics(
        &mut self,
        ctx: &InferenceContext<'db>,
        generics: Option<(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        open: Vec<(Type<'db>, Type<'db>)>,
        joined: &[solve::Joined<'db>],
    ) -> bool {
        let Some((owner, declared_bounds)) = generics else {
            return true;
        };
        if open.is_empty() {
            return true;
        }
        let sol = solve::solve_for_kotlin_applicability(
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
        );
        self.violates_declared_bound = sol.inconsistent && sol.violates_declared_bound;
        !sol.inconsistent
    }
}

fn substitute_callable_inputs<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    param: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    let sub = |ty| crate::walk::call::substitute_type_params(ctx, owner, ty, solved);
    let nullability = param.nullability(ctx.db);
    match param.kind(ctx.db) {
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => {
            let receiver = receiver.map(&sub);
            let params = params.iter().copied().map(&sub).collect();
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver,
                    params,
                    ret: *ret,
                    suspend: *suspend,
                },
                nullability,
            )
        }
        TypeKind::Applied { base, args, outer }
            if crate::subtype_checker::is_kotlin_reflection_callable_class(ctx.db, *base)
                && !args.is_empty() =>
        {
            let last = args.len() - 1;
            let new_args = args
                .iter()
                .enumerate()
                .map(|(i, arg)| {
                    if i == last {
                        arg.clone()
                    } else {
                        match arg {
                            vlie_types::TypeArg::Invariant(t) => {
                                vlie_types::TypeArg::Invariant(sub(*t))
                            }
                            vlie_types::TypeArg::Covariant(t) => {
                                vlie_types::TypeArg::Covariant(sub(*t))
                            }
                            vlie_types::TypeArg::Contravariant(t) => {
                                vlie_types::TypeArg::Contravariant(sub(*t))
                            }
                            vlie_types::TypeArg::Star => vlie_types::TypeArg::Star,
                        }
                    }
                })
                .collect();
            Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: *base,
                    args: new_args,
                    outer: *outer,
                },
                nullability,
            )
        }
        _ => {
            // For SAM or aliased callable targets, keep any type parameter
            // referenced in the callable's return type unsolved so output
            // constraints still participate in the joint solve.
            let return_ty = crate::walk::callable_ref::callable_target_return(ctx, param);
            let filtered: Vec<Type<'db>> = solved
                .iter()
                .enumerate()
                .map(|(i, &ty)| {
                    let var = Type::new(
                        ctx.db,
                        TypeKind::TypeParam {
                            owner,
                            index: i as u16,
                        },
                        vlie_types::Nullability::NotNull,
                    );
                    if return_ty.is_some_and(|ret| contains_type_param(ctx.db, ret, owner, i as u16))
                    {
                        var
                    } else {
                        ty
                    }
                })
                .collect();
            crate::walk::call::substitute_type_params(ctx, owner, param, &filtered)
        }
    }
}

fn contains_type_param<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam {
            owner: o,
            index: i,
        } => *o == owner && *i == index,
        TypeKind::Applied { args, outer, .. } => {
            args.iter()
                .filter_map(|a| a.inner())
                .any(|t| contains_type_param(db, t, owner, index))
                || outer.is_some_and(|o| contains_type_param(db, o, owner, index))
        }
        TypeKind::Array(elem) => contains_type_param(db, *elem, owner, index),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => receiver
            .iter()
            .chain(params.iter())
            .chain(std::iter::once(ret))
            .any(|&t| contains_type_param(db, t, owner, index)),
        TypeKind::Intersection(parts) => parts
            .iter()
            .any(|&t| contains_type_param(db, t, owner, index)),
        _ => false,
    }
}

fn check_generic_method_ref<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    param: Type<'db>,
    arg: Type<'db>,
    adapted_callable_refs: &mut bool,
) -> Option<Type<'db>> {
    match callable_ref::check_against_target(ctx, expr, param) {
        CallableRefFit::Inapplicable => None,
        CallableRefFit::Adapted(ty) => {
            *adapted_callable_refs = true;
            Some(ty)
        }
        CallableRefFit::Direct(ty) => Some(callable_ref::reflected_type_for_target(
            ctx, expr, param, ty,
        )),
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
