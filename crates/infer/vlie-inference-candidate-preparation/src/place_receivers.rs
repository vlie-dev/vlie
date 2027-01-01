// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local-delegate identity and dispatch receiver queries for property reads.

use vlie_salsa::TypeId;
use vlie_type_model::Type;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_type_lookup::body_scope_type_lookup::implicit_receiver_candidates;
use vlie_inference_receiver_lookup::receiver_scope::class_with_members_of;

/// The `by` delegate of a local runs a new getter when it is read and a
/// setter when it is assigned, so neither operation establishes identity.
pub fn delegated_local<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_hir_queries::FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> bool {
    let delegated = |body: &vlie_hir_queries::Body<'db>| {
        body.local_declarations.get(binding).is_some_and(|&stmt| {
            matches!(
                body.stmts[stmt],
                vlie_hir_queries::Stmt::Let {
                    delegate: Some(_),
                    ..
                }
            )
        })
    };
    if owner == ctx.func {
        delegated(&ctx.bwsm.body)
    } else {
        delegated(&vlie_hir_queries::function_body(ctx.db, owner).body)
    }
}

/// The innermost enclosing class that owns or inherits the members of `owner`,
/// applied to its own type parameters.
pub fn dispatch_receiver<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    implicit_receiver_candidates(ctx)
        .into_iter()
        .find(|class| class_with_members_of(ctx, *class, owner).is_some())
}
