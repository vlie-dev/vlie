// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lambda candidate mapping.

use vlie_hir_queries::{ExprId, ReturnScope};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext, LambdaReturnFrame};

use vlie_inference_context::state::Candidate;

/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_candidate_mapping_kotlin::method_reference_attribution::potentially_applicable;

/// Save the facts available on entry and collect local returns for this body.
pub fn begin_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
    in_place: Option<vlie_binary_declarations::InvocationKind>,
    target: Expected<'db>,
) {
    if in_place == Some(vlie_binary_declarations::InvocationKind::AtLeastOnce)
        || (ctx.in_place_closures.contains(&lambda) && in_place.is_none())
    {
        crate::smart_cast_invalidation::clear_assigned_narrowings(ctx, body);
    }
    if ctx.in_place_closures.contains(&lambda) {
        ctx.refinements.record_invocation(lambda);
    }
    ctx.refinements.defer_continuation();
    ctx.refinements.enter_callable();
    let scope = if vlie_inference_context::utils::is_java(ctx) {
        ReturnScope::JavaLambda
    } else {
        ctx.bwsm
            .kotlin_return_scope(lambda, ctx.implicit_lambda_labels.get(&lambda))
    };
    ctx.lambda_return_frames.push(LambdaReturnFrame {
        lambda,
        scope,
        target,
        invocation: in_place,
        return_exits: Vec::new(),
        returns: Vec::new(),
    });
}

/// `candidate` with its parameters in the order of `args`, when the shape of
/// `args` can call it.
pub fn candidate_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    map_kotlin_candidate(ctx, expr_id, args, candidate)
        .filter(|c| potentially_applicable(ctx, c, args))
}

/// The explicit type arguments of the call `expr_id` as the exact solutions
/// of a method with `count` type parameters (JLS 15.12.2.1): they are not
/// inferred, so neither the arguments nor the call's target decide them, and
/// each argument's target is its parameter type with them in place, as the
/// call's own typing takes them (`Matchers.<Field>failSafe(..)` hands its
/// argument `ElementMatcher<? super Field>`, whatever `filter(..)` around it
/// expects). Empty for a call with none and for a count that doesn't match,
/// which is an arity error reported elsewhere.
pub fn explicit_witnesses<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    count: usize,
) -> Vec<(u16, Type<'db>)> {
    let type_args =
        vlie_inference_invocation_java::invocation_checks::explicit_type_args_at(ctx, expr_id);
    if type_args.len() != count {
        return Vec::new();
    }
    let callee_is_java =
        vlie_inference_candidate_mapping_kotlin::kotlin_call_mapping::candidate_is_java(
            ctx,
            &candidate.name,
        );
    vlie_type_nullability_java::adapt_explicit_java_type_args(
        ctx.nullability_scope(),
        callee_is_java,
        &type_args,
    )
    .into_iter()
    .enumerate()
    .filter(|(i, _)| {
        vlie_inference_context::utils::is_java(ctx)
            || !vlie_inference_receiver_lookup::overload_inputs::written_type_args(ctx, expr_id)
                .get(*i)
                .is_some_and(vlie_inference_receiver_lookup::overload_inputs::inferred_type_witness)
    })
    .filter_map(|(i, ty)| u16::try_from(i).ok().map(|idx| (idx, ty)))
    .collect()
}

/// Projects `candidate`'s parameters into the order of `args` for a Kotlin
/// call, returning `None` when Kotlin argument mapping rejects `args`.
pub fn map_kotlin_candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    mut candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    if !vlie_inference_context::utils::is_java(ctx)
        && !vlie_inference_candidate_mapping_kotlin::kotlin_call_mapping::apply_expected_argument_mapping(
            ctx,
            &mut candidate,
            expr_id,
            args,
        )
    {
        return None;
    }
    Some(candidate)
}

/// All non-overridden own and inherited methods of `receiver` named
/// `method_name` whose parameters map to `args` (source and bytecode
/// metadata alike), in override-deduplicated declaration order.
pub fn receiver_member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver);
    crate::kotlin_candidate_members::members_of_classes(
        ctx,
        &classes,
        method_name,
        vlie_inference_receiver_lookup::kotlin_member_signatures::is_super_call(ctx, expr_id),
    )
    .into_iter()
    .filter(|(class, member)| match member.candidate.name {
        ResolvedName::Member {
            owner,
            member_index,
        } if !matches!(class.kind(ctx.db), TypeKind::Applied { base, .. } if *base == owner) => ctx
            .type_decl(owner)
            .member(ctx.db, member_index)
            .is_some_and(|m| vlie_name_resolution::is_inherited(ctx.db, owner, &m)),
        _ => true,
    })
    .filter_map(|(_, member)| map_kotlin_candidate(ctx, expr_id, args, member.candidate))
    .filter(|c| c.takes_arity(args.len()))
    .collect()
}
