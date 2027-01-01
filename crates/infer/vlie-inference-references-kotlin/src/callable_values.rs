// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable value and extension-function applicability.

use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Whether a value of type `value` can be called: it is a function, or it has
/// an `invoke`.
pub fn can_call<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>, value: Type<'db>) -> bool {
    let invoke = vlie_name_resolution::ConventionName::Invoke.as_str();
    let member = || {
        value.nullability(ctx.db) != Nullability::Nullable
            && (matches!(value.kind(ctx.db), TypeKind::Function { .. })
                || vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, value)
                    .into_iter()
                    .any(|class| match class.kind(ctx.db) {
                        TypeKind::Applied { base, .. } => {
                            !vlie_name_resolution::members_over_type_closure(
                                ctx.db, *base, invoke, ctx.file,
                            )
                            .is_empty()
                        }
                        _ => false,
                    }))
    };
    member() || extension_function_takes(ctx, expr, invoke, value)
}

/// Whether an extension function named `name` takes `receiver`.
pub fn extension_function_takes<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> bool {
    crate::qualified_call_candidates::extensions_in_scope(ctx, expr, name, receiver)
        .iter()
        .any(|extension| {
            vlie_inference_context::state::Candidate::extension_function(
                ctx,
                extension,
                extension.site(ctx),
            )
            .is_some_and(|function| {
                vlie_inference_candidate_mapping_kotlin::delegate_extension_probe::extension_probe(
                    ctx, &function, receiver,
                )
                .is_some()
            })
        })
}
