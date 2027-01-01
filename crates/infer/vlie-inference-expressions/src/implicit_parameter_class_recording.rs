// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Records the inferred implicit parameter class at a lambda receiver.

use vlie_hir_queries::{
    CapturedIt, ClassImplicitParams, ImplicitParam, InnerClass, ParameterlessLambda,
};
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_call_completion::implicit_parameter_candidates::CallCandidate;
use vlie_inference_call_completion::implicit_parameter_candidates::candidates_at;
use vlie_inference_receiver_lookup::implicit_parameter_types::implicit_it_type;
/// The implicit parameter that `it` names somewhere.
use vlie_inference_type_lookup::implicit_parameter_context::named_in;

/// Record what `it` names where the body declares `class`, which an `it` in
/// the class's members names too. `it` is never assigned, so its smart casts
/// there hold in the members.
pub fn record_at_class<'db>(
    ctx: &mut InferenceContext<'db>,
    class: InnerClass,
) -> Option<ParameterlessLambda<'db>> {
    let &lambda = ctx.kotlin_sites().class_lambda(&class)?;
    let scope = vlie_name_resolution::capture_scope(&ctx.bwsm, class);
    let read = named_in(ctx, lambda, scope);
    let read_param = read.map_or(ImplicitParam::Absent, |it| {
        implicit_it_type(ctx, it).map_or(ImplicitParam::Unknown, ImplicitParam::Typed)
    });
    let calls = candidates_at(ctx, scope, lambda)
        .into_iter()
        .filter_map(|candidate| match candidate {
            CallCandidate::Implicit(it) => Some(CapturedIt::Parameter {
                param: implicit_it_type(ctx, it)
                    .map_or(ImplicitParam::Unknown, ImplicitParam::Typed),
                read: read.is_some_and(|read| read.lambda == it.lambda),
            }),
            CallCandidate::Captured(param) => Some(CapturedIt::Parameter { param, read: false }),
            CallCandidate::Declared(ResolvedName::Local(binding)) => Some(CapturedIt::Binding {
                owner: ctx.func,
                binding,
            }),
            CallCandidate::Declared(ResolvedName::Captured { owner, binding }) => {
                Some(CapturedIt::Binding { owner, binding })
            }
            CallCandidate::Declared(_) => None,
        })
        .collect();
    ctx.class_implicit_params.insert(
        class,
        ClassImplicitParams {
            read: read_param,
            calls,
        },
    );
    read.map(|it| it.lambda)
}
