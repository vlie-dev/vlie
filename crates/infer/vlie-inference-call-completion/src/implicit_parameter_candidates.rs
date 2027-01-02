// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects call candidates supplied by implicit lambda parameters.

use vlie_hir_queries::{
    CapturedIt, Expr, ExprId, IMPLICIT_PARAMETER, ImplicitParam, ParameterlessLambda, ScopeIdx,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The implicit parameter that `it` names somewhere.
use vlie_inference_context::state::ImplicitIt;
use vlie_inference_receiver_lookup::implicit_parameter_types::callee_type;
use vlie_inference_receiver_lookup::implicit_parameter_types::of;
use vlie_inference_type_attribution::implicit_parameter_inference::inside;

/// A lexical candidate for a dotted invocation of `it`. The outer captured
/// parameters that ordinary reads do not name have no local narrowing key.
#[derive(Clone)]
pub enum CallCandidate<'db> {
    Declared(ResolvedName<'db>),
    Implicit(ImplicitIt<'db>),
    Captured(ImplicitParam<'db>),
}

impl<'db> CallCandidate<'db> {
    pub fn value<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> Option<InferTy<'db>> {
        match self {
            Self::Declared(name) => {
                vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
                    ctx, expr, name,
                )
            }
            Self::Implicit(it) => callee_type(ctx, expr, *it).map(InferTy::Resolved),
            Self::Captured(ImplicitParam::Typed(ty)) => Some(InferTy::Resolved(*ty)),
            Self::Captured(_) => None,
        }
    }

    pub(crate) fn takes_receiver<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        receiver: Type<'db>,
    ) -> bool {
        self.value::<Walk>(ctx, expr).is_some_and(|value| {
            vlie_inference_member_attribution::function_receiver_calls::takes_receiver(
                ctx, &value, receiver,
            )
        })
    }

    pub fn applies<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<
            '_,
            'db,
        >,
        receiver: Type<'db>,
    ) -> bool {
        match self {
            Self::Declared(name) => {
                self.takes_receiver::<Walk>(ctx, call.expr_id, receiver)
                    && crate::extension_applicability::name_applies::<Walk>(
                        ctx,
                        call,
                        receiver,
                        &vlie_inference_overload_applicability::receiver_reachability::Reached::declared(name.clone()),
                    )
            }
            _ => self.value::<Walk>(ctx, call.expr_id).is_some_and(|value| {
                crate::function_value_dispatch::extension_value_applies::<Walk>(ctx, call, &value, receiver)
            }),
        }
    }

    pub fn is_recovery_candidate<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
    ) -> bool {
        match self.value::<Walk>(ctx, expr) {
            Some(InferTy::Resolved(ty)) => matches!(
                vlie_inference_type_attribution::function_value_shapes::extension_function_of(
                    ctx, ty
                )
                .kind(ctx.db),
                TypeKind::Function {
                    receiver: Some(_),
                    ..
                } | TypeKind::Error
                    | TypeKind::InferVar { .. }
            ),
            Some(InferTy::Var(_)) => true,
            None => !matches!(self, Self::Declared(_)),
            _ => false,
        }
    }

    /// Invoke an implicit or declared value, recording its own narrowing or
    /// binding identity. Declared extension functions use ordinary selection.
    pub fn invoke<Walk: vlie_inference_context::ExprWalk<'db>>(
        &self,
        ctx: &mut InferenceContext<'db>,
        call: &vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall<
            '_,
            'db,
        >,
        receiver: Type<'db>,
        fallback: vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback,
    ) -> Option<InferTy<'db>> {
        match self {
            Self::Implicit(it) => crate::function_value_dispatch::implicit_it_call::<Walk>(
                ctx,
                call,
                *it,
                Some(receiver),
                fallback,
            ),
            Self::Captured(_) => {
                let value = self.value::<Walk>(ctx, call.expr_id);
                crate::function_value_dispatch::extension_value_call::<Walk>(
                    ctx,
                    call,
                    value.as_ref(),
                    receiver,
                    fallback,
                )
            }
            Self::Declared(name)
                if vlie_inference_type_attribution::invocation_types::is_lexical_function_value(
                    ctx, name,
                ) =>
            {
                let value = self.value::<Walk>(ctx, call.expr_id);
                let result = crate::function_value_dispatch::extension_value_call::<Walk>(
                    ctx,
                    call,
                    value.as_ref(),
                    receiver,
                    fallback,
                )?;
                vlie_inference_candidate_mapping::receiver_call_candidates::record_value_callee(
                    ctx,
                    call.expr_id,
                    name,
                );
                Some(result)
            }
            Self::Declared(_) => None,
        }
    }
}

/// A dotted call considers declared bindings and implicit parameters in one
/// lexical sequence. Name-read hiding does not remove a call candidate.
pub fn call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Vec<CallCandidate<'db>> {
    let Some(&lambda) = ctx.kotlin_sites().implicit_it(&expr) else {
        return Vec::new();
    };
    candidates_at(ctx, ctx.bwsm.scopes.scope_of(expr), lambda)
}

/// Candidates at.
pub fn candidates_at<'db>(
    ctx: &InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    lambda: ParameterlessLambda<'db>,
) -> Vec<CallCandidate<'db>> {
    let scopes = &ctx.bwsm.scopes;
    let mut bindings: Vec<_> = scopes.bindings_named(scope, IMPLICIT_PARAMETER).collect();
    // Functions at the same lexical block precede values for calls, just
    // as in ordinary Kotlin lexical call selection.
    bindings.sort_by(|(a, a_binding), (b, b_binding)| {
        use std::cmp::Ordering;
        if scopes.block_scope(*a) == scopes.block_scope(*b) {
            (!scopes.is_local_function(*a_binding)).cmp(&(!scopes.is_local_function(*b_binding)))
        } else if scopes.strictly_encloses(*a, *b) {
            Ordering::Greater
        } else if scopes.strictly_encloses(*b, *a) {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    });
    let mut bindings = bindings.into_iter().peekable();
    let mut candidates = Vec::new();
    let mut next = Some(lambda);
    while let Some(lambda) = next {
        let Some(it) = inside(ctx, lambda) else {
            break;
        };
        let ParameterlessLambda::Own(own) = it.lambda else {
            next = Some(it.lambda);
            break;
        };
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[own] else {
            break;
        };
        let Some(level) = scopes.lambda_scopes(scopes.scope_of(body)).next() else {
            break;
        };
        while bindings
            .peek()
            .is_some_and(|(declared, _)| !scopes.strictly_encloses(*declared, level))
        {
            let Some((_, binding)) = bindings.next() else {
                break;
            };
            candidates.push(CallCandidate::Declared(ResolvedName::Local(binding)));
        }
        candidates.push(CallCandidate::Implicit(it));
        next = ctx.kotlin_sites().parameterless_lambda_around(own);
    }
    candidates
        .extend(bindings.map(|(_, binding)| CallCandidate::Declared(ResolvedName::Local(binding))));
    for &candidate in &ctx.enclosing_it_calls {
        candidates.push(match candidate {
            CapturedIt::Binding { owner, binding } => {
                CallCandidate::Declared(ResolvedName::Captured { owner, binding })
            }
            CapturedIt::Parameter { param, read: true } => {
                match of(ParameterlessLambda::Enclosing, param) {
                    Some(it) => CallCandidate::Implicit(it),
                    None => continue,
                }
            }
            CapturedIt::Parameter { param, read: false } => CallCandidate::Captured(param),
        });
    }
    if ctx.enclosing_it_calls.is_empty()
        && matches!(next, Some(ParameterlessLambda::Enclosing))
        && let Some(it) = of(ParameterlessLambda::Enclosing, ctx.enclosing_it)
    {
        candidates.push(CallCandidate::Implicit(it));
    }
    candidates
}
