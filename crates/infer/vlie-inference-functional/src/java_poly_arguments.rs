// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects and completes Java poly-expression arguments and their nested inference constraints.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, TypeArgFit};
use vlie_inference_context::state::{Joined, JoinedKind, LambdaResult, NestedCall};

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_receiver_lookup::java_invocation_parts::Hop;
use vlie_inference_type_attribution::java_postponed_arguments::Waiting;
use vlie_inference_type_attribution::java_postponed_arguments::explicit_type_args_within_bounds;
use vlie_inference_type_attribution::java_postponed_arguments::hop_to;
use vlie_inference_type_attribution::java_postponed_arguments::hop_to_mut;

/// Collect nested waiting.
pub fn collect_nested_waiting<'db>(
    joined: &[Joined<'db>],
    path: &mut Vec<Hop>,
    out: &mut Vec<Waiting<'db>>,
) {
    for (index, j) in joined.iter().enumerate() {
        let mut collect = |result, call: &NestedCall<'db>| {
            path.push(Hop {
                joined: index,
                result,
            });
            out.extend(call.pending.iter().map(|&(pair, arg)| Waiting {
                path: path.clone(),
                pair,
                arg,
            }));
            collect_nested_waiting(&call.joined, path, out);
            path.pop();
        };
        match &j.kind {
            JoinedKind::Call(call) => collect(None, call),
            JoinedKind::Lambda(lambda) => {
                for (index, result) in lambda.results.iter().enumerate() {
                    if let LambdaResult::Call(call) = result {
                        collect(Some(index), call);
                    }
                }
            }
            JoinedKind::MethodRef(_) | JoinedKind::Branches(_) => {}
        }
    }
}

/// Whether `expr` is a generic invocation or diamond whose type its target
/// decides: one that kept its context open, or any poly invocation (JLS
/// 15.12, 15.9.3).
pub fn is_poly<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    ctx.nested_calls.contains_key(&expr)
        || (matches!(
            ctx.bwsm.body.exprs[expr],
            Expr::Call { .. } | Expr::New { diamond: true, .. } | Expr::NewAnonymous { .. }
        ) && vlie_inference_type_attribution::invocation_types::is_poly_argument(ctx, expr))
}

/// Marks the invocation `call` unchecked when `expr`, of type `ty` as its
/// check phase typed it against `target`, converts to `target` only by an
/// unchecked conversion, as a standalone argument's selection would (JLS
/// 15.12.2.6): a lambda result `(Fx) ev()` against `Pub<T>`, or a poly
/// argument that is itself an unchecked invocation and so erased, which
/// reaches its formal only raw.
pub fn mark_if_unchecked<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
    target: Type<'db>,
) {
    if !vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(
        ctx, ty, target,
    ) {
        return;
    }
    // An argument selection already found unchecked is one finding, against
    // whichever form of its formal it was read.
    let unchecked = ctx.unchecked_checked_args.entry(call).or_default();
    if !unchecked.iter().any(|(e, _)| *e == expr) {
        unchecked.push((expr, target));
    }
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&call)
        && !invocation.unchecked_args.iter().any(|(e, _)| *e == expr)
    {
        invocation.unchecked_args.push((expr, target));
    }
}

/// The nested invocation `path` reaches from `joined`.
pub fn nested_at<'a, 'db>(joined: &'a [Joined<'db>], path: &[Hop]) -> Option<&'a NestedCall<'db>> {
    let (&first, rest) = path.split_first()?;
    let call = hop_to(joined, first)?;
    if rest.is_empty() {
        Some(call)
    } else {
        nested_at(&call.joined, rest)
    }
}

/// [`nested_at`], for a change to the nested invocation.
pub fn nested_at_mut<'a, 'db>(
    joined: &'a mut [Joined<'db>],
    path: &[Hop],
) -> Option<&'a mut NestedCall<'db>> {
    let (&first, rest) = path.split_first()?;
    let call = hop_to_mut(joined, first)?;
    if rest.is_empty() {
        Some(call)
    } else {
        nested_at_mut(&mut call.joined, rest)
    }
}

/// Only an Object result takes the descriptor its context supplies (JLS
/// 15.12.3): `void` in an expression statement, the erasure of the type of
/// a cast whose operand the call is, and `Object` anywhere else, an
/// assignment or `return` included.
pub fn polymorphic_result<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    declared: InferTy<'db>,
) -> InferTy<'db> {
    let InferTy::Resolved(ty) = &declared else {
        return declared;
    };
    if !ty.is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject) {
        return declared;
    }
    if ctx.bwsm.body.statement_exprs.contains(&call) {
        return InferTy::Resolved(ctx.unit_type());
    }
    match ctx.polymorphic_cast_targets.get(&call) {
        Some(&target) => InferTy::Resolved(
            vlie_inference_type_attribution::application_diagnostics::erasure(ctx, target),
        ),
        None => declared,
    }
}

/// The expressions the argument `arg` meets its parameter through: each
/// result of a conditional or `switch` argument that holds a lambda, a
/// method reference or a generic invocation, or of a reference conditional
/// (JLS 15.25.3, 18.2.1); `arg` itself otherwise.
pub fn split_leaves<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> Vec<ExprId<'db>> {
    let splits = match &ctx.bwsm.body.exprs[arg] {
        Expr::If { .. } => {
            vlie_inference_type_attribution::application_diagnostics::met_by_form(ctx, arg)
                || vlie_inference_type_attribution::invocation_types::conditional_operand_types(
                    ctx, arg,
                )
                .is_some()
        }
        Expr::Match {
            is_expression: true,
            ..
        } => vlie_inference_type_attribution::application_diagnostics::met_by_form(ctx, arg),
        _ => false,
    };
    if splits {
        vlie_inference_receiver_lookup::overload_inputs::result_leaves(ctx, arg)
    } else {
        vec![arg]
    }
}

/// Record the lambda arguments checked against a sole invocation candidate.
/// Each poly result meets that candidate independently; nested lambdas in
/// a result's body do not belong to the invocation's argument list.
pub fn record_lone_candidate_lambdas<'db>(ctx: &mut InferenceContext<'db>, args: &[ExprId<'db>]) {
    for &arg in args {
        for leaf in split_leaves(ctx, arg) {
            if matches!(ctx.bwsm.body.exprs[leaf], Expr::Lambda { .. }) {
                ctx.lone_candidate_lambdas.insert(leaf);
            }
        }
    }
}

/// The candidates of a Java call with the explicit type arguments
/// `witnesses`, each as those arguments make it
/// ([`vlie_inference_receiver_lookup::overload_inputs::with_type_args_applied`]); a method that isn't
/// generic ignores them.
///
/// A generic method whose explicit type arguments don't fit it is
/// applicable in no phase (JLS 15.12.2.1), javac checking their number and
/// then their bounds before the arguments (`Infer.rawInstantiate`), so it
/// stays a candidate marked by its [`TypeArgFit`]: the call's diagnosis
/// reports it by that reason when it is the only candidate, or the only one
/// beside candidates of another arity, J11007 as javac's
/// `wrong.number.type.args` and J11011 as its
/// `explicit.param.do.not.conform.to.bounds`, and among the inapplicable
/// candidates of J11002 when it isn't, and a call typed with no applicable
/// candidate prefers one that fits
/// (`CallSelectionOps::typed_candidate`).
pub fn with_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    lists: Vec<Candidate<'db>>,
    witnesses: &[Type<'db>],
) -> Vec<Candidate<'db>> {
    if witnesses.is_empty() {
        return lists;
    }
    lists
        .iter()
        .map(|sig| {
            let Some(own) = sig.type_params.as_ref() else {
                return sig.clone();
            };
            if own.names.len() != witnesses.len() {
                return Candidate {
                    type_arg_fit: TypeArgFit::WrongCount,
                    ..sig.clone()
                };
            }
            let mut applied =
                vlie_inference_receiver_lookup::overload_inputs::with_type_args_applied(
                    ctx, sig, own, witnesses,
                );
            if !explicit_type_args_within_bounds(ctx, own, witnesses) {
                applied.type_arg_fit = TypeArgFit::OutsideBounds;
            }
            applied
        })
        .collect()
}
