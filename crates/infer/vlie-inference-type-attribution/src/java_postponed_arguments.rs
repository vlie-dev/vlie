// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracks deferred Java invocation arguments and their nested constraint paths.

use vlie_hir_queries::ExprId;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::OwnTypeParams;
use vlie_inference_context::state::{Joined, JoinedKind, LambdaResult, NestedCall};

/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_receiver_lookup::java_invocation_parts::Hop;

/// One argument waiting in the check phase, where it sits: the hops from the
/// invocation down to the nested invocation it is an argument of, then its
/// pair there.
pub struct Waiting<'db> {
    pub path: Vec<Hop>,
    pub pair: usize,
    pub arg: ExprId<'db>,
}

/// Whether each explicit type argument `witnesses` gives a Java method's
/// type parameter `own` is within that parameter's declared bounds, the
/// witnesses substituted for the method's type parameters in each bound
/// (JLS 15.12.2.2-4). The test is subtyping (JLS 4.10) or unchecked
/// conversion (JLS 5.1.9), as javac's `Infer.rawInstantiate` applies
/// `Types.isSubtypeUnchecked`, so a class implementing raw
/// `Comparable` meets `<T extends Comparable<T>>`. A witness or bound with
/// an error passes.
pub fn explicit_type_args_within_bounds<'db>(
    ctx: &InferenceContext<'db>,
    own: &OwnTypeParams<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    if witnesses.iter().any(|w| w.has_error(ctx.db)) {
        return true;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view).strict();
    witnesses.iter().zip(&own.bounds).all(|(&witness, bounds)| {
        // Java type-argument bound checking follows JLS §4.10 where nullness
        // does not participate; Kotlin's JVM-projected declarations still
        // carry `NotNull` on their bounds while Java witnesses are `Unknown`.
        let witness_plain = witness.with_nullability_stripped(ctx.db);
        bounds.iter().all(|&raw_bound| {
            let bound = vlie_inference_context::utils::substitute_type_params(
                ctx, own.owner, raw_bound, witnesses,
            );
            let bound_plain = bound.with_nullability_stripped(ctx.db);
            bound.has_error(ctx.db)
                || checker.is_subtype(witness_plain, bound_plain)
                || vlie_inference_receiver_lookup::overload_inputs::permits_unchecked_conversion(
                    ctx,
                    witness_plain,
                    bound_plain,
                )
        })
    })
}

/// The nested invocation one hop `hop` from `joined` reaches.
pub fn hop_to<'a, 'db>(joined: &'a [Joined<'db>], hop: Hop) -> Option<&'a NestedCall<'db>> {
    match (&joined.get(hop.joined)?.kind, hop.result) {
        (JoinedKind::Call(call), None) => Some(call),
        (JoinedKind::Lambda(lambda), Some(r)) => match lambda.results.get(r)? {
            LambdaResult::Call(call) => Some(call),
            LambdaResult::Type(_) | LambdaResult::Branches(_) => None,
        },
        _ => None,
    }
}

/// [`hop_to`], for a change to the nested invocation.
pub fn hop_to_mut<'a, 'db>(
    joined: &'a mut [Joined<'db>],
    hop: Hop,
) -> Option<&'a mut NestedCall<'db>> {
    match (&mut joined.get_mut(hop.joined)?.kind, hop.result) {
        (JoinedKind::Call(call), None) => Some(call),
        (JoinedKind::Lambda(lambda), Some(r)) => match lambda.results.get_mut(r)? {
            LambdaResult::Call(call) => Some(call),
            LambdaResult::Type(_) | LambdaResult::Branches(_) => None,
        },
        _ => None,
    }
}

/// The variables of `owner`, `count` of them, a waiting argument at
/// `formal` takes as inputs, the function type's parameters, or as outputs,
/// its result (JLS 18.5.2.2); a bare variable is both.
pub fn variables_in<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    count: usize,
    formal: Type<'db>,
    inputs: bool,
) -> Vec<u16> {
    let parts: Vec<Type<'db>> = match formal.kind(ctx.db) {
        TypeKind::TypeParam { .. } => vec![formal],
        _ => match vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
            formal, ctx,
        ) {
            Some((params, _)) if inputs => params,
            Some((_, ret)) => vec![ret],
            None => Vec::new(),
        },
    };
    (0..count)
        .map(|i| u16::try_from(i).unwrap_or(u16::MAX))
        .filter(|&i| {
            parts
                .iter()
                .any(|p| p.mentions_type_param(ctx.db, owner, i))
        })
        .collect()
}
