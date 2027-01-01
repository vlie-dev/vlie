// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Collects extension members declared by a receiver class.

use vlie_hir_queries::{ExprId, PropertyReceiver};

use vlie_inference_context::context::InferenceContext;

/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.
use vlie_inference_candidate_mapping::extension_member_lookup::extension_functions_of;
use vlie_inference_overload_applicability::receiver_reachability::Reached;

/// The extension functions named `name` that a receiver a function literal,
/// an extension, or a smart cast gives at `expr` has as members, as a DSL's
/// `operator fun String.unaryPlus()` is one of its builder: those `accepts`
/// takes of the nearest receiver with one.
pub fn member_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> smallvec::SmallVec<[Reached<'db>; 1]> {
    let receivers =
        vlie_inference_receiver_lookup::lexical_receiver_tower::lexical_receivers(ctx, expr);
    let smart_cast_end = receivers
        .iter()
        .rposition(|receiver| receiver.smart_cast)
        .map_or(0, |outermost| outermost + 1);
    receivers
        .into_iter()
        .enumerate()
        .filter(|(index, receiver)| {
            *index < smart_cast_end
                || receiver.resolves_members
                || matches!(receiver.id, PropertyReceiver::Extension(_))
        })
        .map(|(_, receiver)| extension_functions_of(ctx, receiver.ty, name, accepts))
        .find(|functions| !functions.is_empty())
        .unwrap_or_default()
}
