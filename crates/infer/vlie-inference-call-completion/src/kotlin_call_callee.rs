// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Kotlin call passes its arguments to, before their types are known: a
//! function, or the value a name holds.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ConventionName;
use vlie_type_model::{InferTy, Type, TypeKind};

use crate::call_result_completion::{called_through_receiver, value_in_scope};
use crate::invocation_and_lambda_attribution::resolve_call_targets;
use vlie_inference_candidate_preparation::candidate_preparation::CalledValue;
use vlie_inference_context::context::{Expected, InferenceContext};

use crate::kotlin_call_postponed::Targets;

/// What a Kotlin call passes its arguments to.
pub(crate) enum Callee<'a, 'db> {
    /// A function of this name: a member or an extension of the receiver's
    /// type, or without a receiver, one in scope.
    Function(Option<InferTy<'db>>, &'a str),
    /// A value of a function type, which declares these parameters.
    Value(Vec<Type<'db>>),
}

impl<'db> Callee<'_, 'db> {
    /// What the callee expects of each argument, as far as the types
    /// `known_arg_tys` of the arguments typed so far tell. Empty when it is
    /// no function of the name that takes the arguments.
    pub(crate) fn expected<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Targets<'db> {
        match self {
            Self::Function(receiver, name) => resolve_call_targets::<Walk>(
                ctx,
                expr_id,
                receiver.as_ref(),
                name,
                args,
                known_arg_tys,
            )
            .unwrap_or_else(|| Targets::recovery(ctx, args, Vec::new())),
            Self::Value(params) => Targets::recovery(
                ctx,
                args,
                params
                    .iter()
                    .map(|&param| Expected::Type(InferTy::Resolved(param)))
                    .collect(),
            ),
        }
    }

    /// The targets of the one function the call chooses before attributing
    /// its pending lambdas. A value of a function type has no overloads.
    pub(crate) fn chosen<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Option<Vec<Expected<'db>>> {
        match self {
            Self::Function(receiver, name) => {
                crate::invocation_and_lambda_attribution::chosen_expected_types::<Walk>(
                    ctx,
                    expr_id,
                    receiver.as_ref(),
                    name,
                    args,
                    known_arg_tys,
                )
            }
            Self::Value(_) => None,
        }
    }

    /// Whether the callee takes arguments of the types `known_arg_tys`, as
    /// far as they are known.
    pub(crate) fn takes<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> bool {
        match self {
            Self::Function(receiver, name) => {
                crate::invocation_and_lambda_attribution::takes_known_args::<Walk>(
                    ctx,
                    expr_id,
                    receiver.as_ref(),
                    name,
                    args,
                    known_arg_tys,
                )
            }
            Self::Value(params) => {
                // `callee` constructs value parameters in call-site order
                // and only for the call's arity. Known types have one slot
                // per argument, including unattributed arguments.
                debug_assert_eq!(params.len(), known_arg_tys.len());
                let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
                params
                    .iter()
                    .zip(known_arg_tys)
                    .all(|(&param, known)| known.is_none_or(|ty| checker.is_assignable(ty, param)))
            }
        }
    }

    /// The argument positions at which the functions the call can mean
    /// expect different types.
    pub(crate) fn disagreements<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr_id: ExprId<'db>,
        args: &[ExprId<'db>],
        known_arg_tys: &[Option<Type<'db>>],
    ) -> Vec<bool> {
        match self {
            Self::Function(receiver, name) => {
                crate::invocation_and_lambda_attribution::positions_candidates_disagree_on::<Walk>(
                    ctx,
                    expr_id,
                    receiver.as_ref(),
                    name,
                    args,
                    known_arg_tys,
                )
            }
            Self::Value(_) => vec![false; args.len()],
        }
    }
}

/// A Kotlin call as it is written, before the types of its arguments are known.
pub(crate) struct CallSite<'a, 'db> {
    pub(crate) expr_id: ExprId<'db>,
    pub(crate) receiver: Option<ExprId<'db>>,
    pub(crate) name: &'a str,
    pub(crate) args: &'a [ExprId<'db>],
    /// The types of the arguments typed so far.
    pub(crate) known_args: &'a [Option<Type<'db>>],
    /// An unknown type for each argument.
    pub(crate) no_known_args: &'a [Option<Type<'db>>],
}

impl<'db> CallSite<'_, 'db> {
    /// Whether `callee` takes the arguments by their shape and known types.
    fn fits<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        callee: &Callee<'_, 'db>,
    ) -> bool {
        callee.takes::<Walk>(ctx, self.expr_id, self.args, self.known_args)
    }

    /// Whether `callee` says what the arguments are, though the call may not
    /// mean it.
    fn recovers<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        callee: &Callee<'_, 'db>,
    ) -> bool {
        !callee
            .expected::<Walk>(ctx, self.expr_id, self.args, self.no_known_args)
            .types
            .is_empty()
    }
}

/// What the call `site`, on a receiver of the type `receiver_ty`, passes its
/// arguments to. A call of a value, `it` or a property of the receiver, calls
/// the function its function type describes, or else the `invoke` operator of
/// its class. Any other name without a receiver is looked up in the scopes
/// around the call, which hold values and functions alike. A value that only
/// a top-level extension `invoke` calls comes after every function of the
/// name, and one that a scoped extension `invoke` calls comes with the value.
pub(crate) fn callee<'a, 'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    site: &CallSite<'a, 'db>,
    receiver_ty: Option<InferTy<'db>>,
) -> Callee<'a, 'db> {
    let args = site.args;
    if vlie_inference_context::utils::is_java(ctx) || args.is_empty() {
        return Callee::Function(receiver_ty, site.name);
    }
    let called = |ty: InferTy<'db>| CalledValue {
        ty,
        takes_receiver: false,
    };
    let scoped = |ty: &InferTy<'db>| {
        matches!(ty, InferTy::Resolved(value)
            if crate::function_value_dispatch::scoped_extension_so_far::<Walk>(ctx, site.expr_id, *value, site.known_args))
    };
    let function = Callee::Function(receiver_ty, site.name);
    let mut is_scoped_ext = None;
    let mut function_fits = None;
    let value = match (site.receiver, &function) {
        (None, _) => match vlie_inference_type_lookup::implicit_parameter_context::implicit_it(
            ctx,
            site.expr_id,
        ) {
            Some(it) => vlie_inference_receiver_lookup::implicit_parameter_types::callee_type(
                ctx,
                site.expr_id,
                it,
            )
            .map(|ty| called(InferTy::Resolved(ty))),
            None => value_in_scope::<Walk>(ctx, site.expr_id, site.name)
                .filter(|ty| {
                    let s = scoped(ty);
                    is_scoped_ext = Some(s);
                    if s {
                        true
                    } else {
                        let fits = site.fits::<Walk>(ctx, &function);
                        function_fits = Some(fits);
                        !fits
                    }
                })
                .map(called),
        },
        // A literal is an object of its default type.
        (Some(_), Callee::Function(Some(ty), _)) if !matches!(ty, InferTy::Var(_)) => {
            let ty = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty);
            called_through_receiver::<Walk>(
                ctx,
                site.expr_id,
                site.receiver,
                ty,
                site.name,
                args,
                site.known_args,
            )
        }
        _ => None,
    };
    let Some(CalledValue {
        ty: InferTy::Resolved(value),
        takes_receiver,
    }) = value
    else {
        return function;
    };
    // A type that is not known yet names no `invoke`.
    if matches!(
        value.kind(ctx.db),
        TypeKind::Error | TypeKind::InferVar { .. }
    ) {
        return function;
    }
    if let TypeKind::Function {
        receiver, params, ..
    } = value.kind(ctx.db)
    {
        // An extension function type takes its receiver before the call's dot
        // or as the first argument.
        return match receiver {
            Some(own) if !takes_receiver && args.len() == params.len() + 1 => Callee::Value(
                std::iter::once(*own)
                    .chain(params.iter().copied())
                    .collect(),
            ),
            _ if args.len() == params.len() => Callee::Value(params.to_vec()),
            _ => function,
        };
    }
    let invoke = |class: Type<'db>| {
        Callee::Function(
            Some(InferTy::Resolved(class)),
            ConventionName::Invoke.as_str(),
        )
    };
    let has_known = site.known_args.iter().any(Option::is_some);
    let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, value);
    let own = classes.iter().copied().find(|&class| {
        let candidates =
            vlie_inference_expression_disambiguation::bare_call_priority::invoke_candidates(ctx, site.expr_id, class, args);
        if has_known {
            candidates.iter().any(|c| {
                vlie_inference_expression_disambiguation::callback_candidate_filtering::candidate_fits_known_args(
                    ctx,
                    c,
                    args,
                    site.known_args,
                )
            })
        } else {
            !candidates.is_empty()
        }
    });
    if let Some(class) = own {
        return invoke(class);
    }
    if site.receiver.is_none() && is_scoped_ext.unwrap_or_else(|| scoped(&InferTy::Resolved(value)))
    {
        return invoke(value);
    }
    let mut callees = vec![function];
    // An extension `invoke` takes a value of a type variable too, which is of
    // no class of its own.
    let itself = (!classes.contains(&value)).then_some(value);
    callees.extend(classes.into_iter().chain(itself).map(invoke));
    // Where nothing takes the call, a callee it can't access still says what
    // its arguments are.
    let chosen = callees
        .iter()
        .enumerate()
        .position(|(i, callee)| {
            if i == 0
                && let Some(fits) = function_fits
            {
                fits
            } else {
                site.fits::<Walk>(ctx, callee)
            }
        })
        .or_else(|| {
            callees
                .iter()
                .position(|callee| site.recovers::<Walk>(ctx, callee))
        })
        .unwrap_or(0);
    callees.swap_remove(chosen)
}
