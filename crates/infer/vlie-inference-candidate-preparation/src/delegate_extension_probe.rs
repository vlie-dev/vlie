// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Probes an extension property's delegated receiver and result type.

use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, CandidateResult};

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by the convention analysis for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.
use vlie_inference_overload_applicability::delegate_receiver_solving::receiver_constraint;
use vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution;

/// [`extension_result`] with the captured types that the solution holds,
/// which the property's published type approximates.
pub fn captured_extension_result<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    let own = extension.type_params.as_ref()?;
    let solution = receiver_constraint(ctx, *extension.params.first()?, own, receiver);
    let arguments: Vec<_> = solution
        .types_or_error(ctx.db)
        .into_iter()
        .zip(&solution.inputs)
        .map(|(ty, captured)| captured.unwrap_or(ty))
        .collect();
    let result = extension.result.read(ctx);
    Some(vlie_inference_context::utils::substitute_type_params(
        ctx, own.owner, result, &arguments,
    ))
}

/// [`extension_result`] before `extension` is chosen: asking records no use
/// of an inferred result.
pub fn extension_probe<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<CandidateResult<'db>> {
    let solved = receiver_solution(ctx, extension, receiver)?;
    Some(extension.result.map(|result| match &extension.type_params {
        Some(own) => {
            vlie_inference_context::utils::substitute_type_params(ctx, own.owner, result, &solved)
        }
        None => result,
    }))
}

/// The result type of the extension function `extension`, whose first
/// parameter is its receiver, on a receiver of type `receiver`: its own type
/// parameters take what the receiver gives them, so `getValue` on a
/// `Lazy<String>` gives a `String`. `None` when it takes no such receiver.
pub fn extension_result<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Type<'db>> {
    extension_probe(ctx, extension, receiver).map(|result| result.read(ctx))
}
