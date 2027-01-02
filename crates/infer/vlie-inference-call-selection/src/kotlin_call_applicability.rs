// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Argument applicability checks for a single
//! [`vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate`],
//! including callable-reference probing (direct vs. adapted) and
//! nested-call solving.

use vlie_hir_queries::ExprId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_expression_disambiguation::callable_ref_mod as callable_ref;
use vlie_inference_expression_disambiguation::callable_ref_mod::CallableRefFit;
use vlie_inference_overload_applicability::call_constraints::{self, Problem};
use vlie_inference_receiver_lookup::overload_inputs::candidate_generics;
use vlie_inference_type_attribution::application_diagnostics::lambda_arity_fits;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate;

/// Applicability operations on [`KotlinCandidate`].
pub trait KotlinCandidateApplicabilityOps<'db>: Sized {
    /// Whether this candidate's mapped parameters accept `args` (with HIR
    /// expressions `expressions`), recording `adapted_callable_refs` when a
    /// callable-reference argument fits only through adaptation.
    fn applies<Walk: vlie_inference_context::ExprWalk<'db>>(
        &mut self,
        ctx: &InferenceContext<'db>,
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool;
    /// Check the candidate's declared extension receiver against `called_on`:
    /// generic receivers that mention the candidate's own type parameters join
    /// `open`, while non-generic (or non-parameter-mentioning) receivers are
    /// subtype-checked directly so mismatched concrete or function receivers
    /// are rejected (`KProperty<String?>` vs `KProperty<Iterable<String?>>`).
    fn check_extension_receiver(
        &mut self,
        ctx: &InferenceContext<'db>,
        generics: Option<&(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        open: &mut Vec<(Type<'db>, Type<'db>)>,
    ) -> bool;
    fn check_open_generics(
        &mut self,
        ctx: &InferenceContext<'db>,
        generics: Option<(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        open: Vec<(Type<'db>, Type<'db>)>,
        joined: &[call_constraints::Joined<'db>],
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool;
}

impl<'db> KotlinCandidateApplicabilityOps<'db> for KotlinCandidate<'db> {
    /// Whether this candidate's mapped parameters accept `args` (with HIR
    /// expressions `expressions`), recording `adapted_callable_refs` when a
    /// callable-reference argument fits only through adaptation.
    fn applies<Walk: vlie_inference_context::ExprWalk<'db>>(
        &mut self,
        ctx: &InferenceContext<'db>,
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool {
        let Some(params) = &self.effective_params else {
            return false;
        };
        if !self.signature.type_args_fit()
            || !vlie_inference_type_attribution::functional_targets::literal_input_counts_fit(
                ctx,
                expressions,
                params,
            )
        {
            return false;
        }
        let generics = candidate_generics(ctx, &self.signature);
        let mut rigid = SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .clone(),
        );
        let mut lenient = SubtypeChecker::new(ctx.db, ctx.view);
        let mut open = Vec::new();
        let mut joined = Vec::new();
        let mut deferred_refs = Vec::new();
        let mut body_bounds = Vec::new();
        let lambda_return_resolution = !expressions.is_empty()
            && vlie_inference_candidate_mapping::kotlin_call_priority::has_lambda_return_resolution(
                ctx,
                &self.signature.name,
            );
        for (index, (&param, &arg)) in params.iter().zip(args).enumerate() {
            let expr = expressions.get(index).copied();
            let arg = if lambda_return_resolution {
                expr.and_then(|lambda| {
                    vlie_inference_expression_disambiguation::integer_literal::contextual_lambda_type(
                        ctx, lambda, param, arg,
                    )
                })
                .unwrap_or(arg)
            } else {
                arg
            };
            let is_method_ref = expr.is_some_and(|e| {
                matches!(
                    ctx.bwsm.body.exprs[e],
                    vlie_hir_queries::Expr::MethodRef { .. }
                )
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
                    && let Some(kind) =
                        crate::postponed_argument_facts::joint_argument::<Walk>(ctx, expr, param)
                {
                    joined.push(call_constraints::Joined {
                        pair: open.len(),
                        kind,
                    });
                }
                open.push((param, arg));
                continue;
            }
            if !check_concrete_arg::<Walk>(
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
            if !param.has_error(ctx.db) && !arg.has_error(ctx.db) && !is_method_ref {
                if vlie_inference_context::utils::type_contains_any_postponed(ctx, param) {
                    vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_bindings(
                        ctx,
                        param,
                        arg,
                        &mut body_bounds,
                    );
                }
                if vlie_inference_context::utils::type_contains_any_postponed(ctx, arg) {
                    vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_from_expected(
                        ctx,
                        arg,
                        param,
                        vlie_inference_constraints::BoundKind::Upper,
                        &mut body_bounds,
                    );
                }
            }
        }
        if ctx.pcla.argument_conflicts(ctx.db, &body_bounds) {
            return false;
        }
        if !self.check_extension_receiver(ctx, generics.as_ref(), &mut open) {
            return false;
        }
        if !deferred_refs.is_empty() {
            let partial_args = if let Some((owner, declared_bounds)) = &generics
                && !open.is_empty()
            {
                let sol = call_constraints::solve_for_kotlin_applicability(
                    ctx,
                    &Problem {
                        call: None,
                        owner: *owner,
                        declared_bounds: declared_bounds.clone(),
                        pairs: open.clone(),
                        return_target: None,
                        recorded: Vec::new(),
                        exact: Vec::new(),
                        mode: vlie_inference_constraints::CompletionMode::Kotlin(
                            vlie_inference_constraints::KotlinCompletionMode::Partial,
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
                            .unwrap_or_else(|| match u16::try_from(i) {
                                Ok(index) => Type::new(
                                    ctx.db,
                                    TypeKind::TypeParam {
                                        owner: *owner,
                                        index,
                                    },
                                    vlie_type_model::Nullability::NotNull,
                                ),
                                Err(_) => Type::new_error(ctx.db),
                            })
                    })
                    .collect();
                Some((*owner, args))
            } else {
                None
            };
            for (expr, param, arg) in deferred_refs {
                let probe_param = match &partial_args {
                    Some((owner, solved)) => substitute_callable_inputs(ctx, *owner, param, solved),
                    None => param,
                };
                let Some(actual) = check_generic_method_ref::<Walk>(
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
        self.check_open_generics(ctx, generics, open, &joined, args, expressions)
    }

    /// Check the candidate's declared extension receiver against `called_on`:
    /// generic receivers that mention the candidate's own type parameters join
    /// `open`, while non-generic (or non-parameter-mentioning) receivers are
    /// subtype-checked directly so mismatched concrete or function receivers
    /// are rejected (`KProperty<String?>` vs `KProperty<Iterable<String?>>`).
    fn check_extension_receiver(
        &mut self,
        ctx: &InferenceContext<'db>,
        generics: Option<&(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        open: &mut Vec<(Type<'db>, Type<'db>)>,
    ) -> bool {
        if self.extension_receiver_has_error {
            return true;
        }
        let (Some(ext_recv), Some(called_on)) = (self.extension_receiver, self.signature.called_on)
        else {
            return true;
        };
        if called_on.has_error(ctx.db) || ext_recv.has_error(ctx.db) {
            return true;
        }
        if let Some((owner, _)) = generics
            && ext_recv.mentions_type_param_of(ctx.db, *owner)
        {
            open.push((ext_recv, called_on));
            return true;
        }
        let mut checker = SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .clone(),
        )
        .with_flexible_platform();
        if checker.is_subtype(called_on, ext_recv) {
            return true;
        }
        if called_on.nullability(ctx.db) == vlie_type_model::Nullability::Nullable
            && checker.is_subtype(
                vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, called_on),
                ext_recv,
            )
        {
            self.nullable_extension_receiver_mismatch = true;
        }
        false
    }

    fn check_open_generics(
        &mut self,
        ctx: &InferenceContext<'db>,
        generics: Option<(vlie_salsa::TypeId<'db>, Vec<Vec<Type<'db>>>)>,
        open: Vec<(Type<'db>, Type<'db>)>,
        joined: &[call_constraints::Joined<'db>],
        args: &[Type<'db>],
        expressions: &[ExprId<'db>],
    ) -> bool {
        let Some((owner, declared_bounds)) = generics else {
            return true;
        };
        if open.is_empty() {
            return true;
        }
        let sol = call_constraints::solve_for_kotlin_applicability(
            ctx,
            &Problem {
                call: None,
                owner,
                declared_bounds,
                pairs: open,
                return_target: None,
                recorded: Vec::new(),
                exact: Vec::new(),
                mode: vlie_inference_constraints::CompletionMode::Kotlin(
                    vlie_inference_constraints::KotlinCompletionMode::Partial,
                ),
                exceptions: Default::default(),
            },
            joined,
            self.signature.result.probe(),
        );
        self.violates_declared_bound = sol.inconsistent && sol.violates_declared_bound;
        if sol.inconsistent {
            return false;
        }
        if let Some(params) = &self.effective_params {
            let solved: Vec<Type<'db>> = sol
                .types
                .iter()
                .enumerate()
                .map(|(i, ty)| {
                    ty.unwrap_or_else(|| match u16::try_from(i) {
                        Ok(index) => Type::new(
                            ctx.db,
                            TypeKind::TypeParam { owner, index },
                            vlie_type_model::Nullability::NotNull,
                        ),
                        Err(_) => Type::new_error(ctx.db),
                    })
                })
                .collect();
            for (index, (&param, &arg)) in params.iter().zip(args).enumerate() {
                let Some(&expr) = expressions.get(index) else {
                    continue;
                };
                if !arg.has_error(ctx.db)
                    || !matches!(
                        ctx.bwsm.body.exprs[expr],
                        vlie_hir_queries::Expr::Lambda { .. }
                    )
                {
                    continue;
                }
                let resolved = vlie_inference_context::utils::substitute_type_params(
                    ctx, owner, param, &solved,
                );
                if !resolved.has_error(ctx.db)
                    && !resolved.mentions_type_param_of(ctx.db, owner)
                    && !untyped_lambda_accepts_param(ctx, expr, resolved)
                {
                    return false;
                }
            }
        }
        true
    }
}

/// Whether an untyped Kotlin lambda `expr` can be passed to a resolved formal
/// parameter type `param` during pre-lambda overload selection.
fn untyped_lambda_accepts_param<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    param: Type<'db>,
) -> bool {
    let vlie_hir_queries::Expr::Lambda { params, .. } = &ctx.bwsm.body.exprs[expr] else {
        return true;
    };
    if vlie_type_views::kotlin_view::primitive_of(ctx.db, param).is_some()
        || vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, param).is_some()
        || vlie_inference_overload_applicability::functional_descriptors::takes_no_lambda(
            param, ctx,
        )
        || vlie_inference_overload_applicability::functional_descriptors::is_non_object_class(
            param, ctx,
        )
    {
        return false;
    }
    vlie_inference_type_attribution::functional_targets::literal_meets_function_type(
        ctx,
        expr,
        params.len(),
        param,
    )
    .unwrap_or(true)
}

fn substitute_callable_inputs<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    param: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    let sub = |ty| vlie_inference_context::utils::substitute_type_params(ctx, owner, ty, solved);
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
            if vlie_type_views::function_class::is_kotlin_reflection_callable_class(
                ctx.db, *base,
            ) && !args.is_empty() =>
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
                            vlie_type_model::TypeArg::Invariant(t) => {
                                vlie_type_model::TypeArg::Invariant(sub(*t))
                            }
                            vlie_type_model::TypeArg::Covariant(t) => {
                                vlie_type_model::TypeArg::Covariant(sub(*t))
                            }
                            vlie_type_model::TypeArg::Contravariant(t) => {
                                vlie_type_model::TypeArg::Contravariant(sub(*t))
                            }
                            vlie_type_model::TypeArg::Star => vlie_type_model::TypeArg::Star,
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
            let return_ty =
                vlie_inference_expression_disambiguation::callable_ref_mod::callable_target_return(
                    ctx, param,
                );
            let filtered: Vec<Type<'db>> = solved
                .iter()
                .enumerate()
                .map(|(i, &ty)| {
                    let Ok(idx) = u16::try_from(i) else {
                        return ty;
                    };
                    let var = Type::new(
                        ctx.db,
                        TypeKind::TypeParam { owner, index: idx },
                        vlie_type_model::Nullability::NotNull,
                    );
                    if return_ty.is_some_and(|ret| ret.mentions_type_param(ctx.db, owner, idx)) {
                        var
                    } else {
                        ty
                    }
                })
                .collect();
            vlie_inference_context::utils::substitute_type_params(ctx, owner, param, &filtered)
        }
    }
}

fn check_generic_method_ref<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    param: Type<'db>,
    arg: Type<'db>,
    adapted_callable_refs: &mut bool,
) -> Option<Type<'db>> {
    let fit = callable_ref::check_against_target::<Walk>(ctx, expr, param);
    if fit == CallableRefFit::Inapplicable {
        return None;
    }
    *adapted_callable_refs |= matches!(fit, CallableRefFit::Adapted(_));
    Some(match fit {
        // The recorded type may come from another target, so the match
        // against this one supplies the evidence.
        CallableRefFit::Direct(ty) => callable_ref::reflected_type_for_target(ctx, expr, param, ty),
        fit => fit.constraint_type(ctx, expr, param, arg),
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "checks one concrete formal parameter using shared subtype checkers"
)]
fn check_concrete_arg<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        match callable_ref::check_against_target::<Walk>(ctx, expr, param) {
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
        return !call_constraints::solve_joint(
            ctx,
            &Problem {
                call: Some(nested.call),
                owner: nested.owner,
                declared_bounds: nested.declared_bounds.clone(),
                pairs: nested.pairs.clone(),
                return_target: Some((nested.ret, param)),
                recorded: nested.recorded.clone(),
                exact: nested.exact.clone(),
                mode: vlie_inference_constraints::CompletionMode::Kotlin(
                    vlie_inference_constraints::KotlinCompletionMode::Full,
                ),
                exceptions: Default::default(),
            },
            &nested.joined,
            call_constraints::Retry::Never,
        )
        .inconsistent;
    }
    if let Some(leaves) =
        expr.and_then(|e| crate::postponed_argument_facts::branch_results::<Walk>(ctx, e))
    {
        return leaves.into_iter().all(|(leaf, nullable_target)| {
            let target = if nullable_target {
                param.or_null(ctx.db)
            } else {
                param
            };
            if let Some(nested) = ctx.nested_calls.get(&leaf) {
                !call_constraints::solve_joint(
                    ctx,
                    &Problem {
                        call: Some(nested.call),
                        owner: nested.owner,
                        declared_bounds: nested.declared_bounds.clone(),
                        pairs: nested.pairs.clone(),
                        return_target: Some((nested.ret, target)),
                        recorded: nested.recorded.clone(),
                        exact: nested.exact.clone(),
                        mode: vlie_inference_constraints::CompletionMode::Kotlin(
                            vlie_inference_constraints::KotlinCompletionMode::Full,
                        ),
                        exceptions: Default::default(),
                    },
                    &nested.joined,
                    call_constraints::Retry::Never,
                )
                .inconsistent
            } else {
                let leaf_ty = vlie_inference_receiver_lookup::overload_inputs::arg_type(
                    ctx,
                    &ctx.expr_ty(leaf),
                );
                if leaf_ty.has_error(ctx.db) {
                    true
                } else {
                    let checker = if matches!(leaf_ty.kind(ctx.db), TypeKind::TypeParam { .. }) {
                        &mut *lenient
                    } else {
                        &mut *rigid
                    };
                    checker.is_assignable(leaf_ty, target)
                }
            }
        });
    }
    if let Some(expr) = expr
        && arg.has_error(ctx.db)
        && matches!(
            ctx.bwsm.body.exprs[expr],
            vlie_hir_queries::Expr::Lambda { .. }
        )
        && !untyped_lambda_accepts_param(ctx, expr, param)
    {
        return false;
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
    // A nominal function implementation can undergo both the Kotlin
    // function-value-to-SAM and suspend conversion in one argument. Compare
    // its actual inherited signature, not just the SAM's arity. A value
    // already implementing the target interface needs no conversion.
    if vlie_type_relations::subtype_checker::function_value_signature(ctx.db, actual, true)
        .is_none()
        && !checker.is_subtype(actual, param)
        && let Some(target) =
            vlie_inference_overload_applicability::functional_descriptors::function_type(param, ctx)
        && let Some((parameters, ret, suspend)) =
            vlie_type_relations::subtype_checker::function_value_signature_in_view(
                ctx.db, ctx.view, actual, true,
            )
    {
        let actual_fn = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: parameters.into_boxed_slice(),
                ret,
                suspend: suspend || target.suspend,
            },
            actual.nullability(ctx.db),
        );
        let target_fn = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: target.receiver.into_iter().chain(target.params).collect(),
                ret: target.ret,
                suspend: target.suspend,
            },
            param.nullability(ctx.db),
        );
        return checker.is_assignable(actual_fn, target_fn);
    }
    checker.is_assignable(actual, param)
}
