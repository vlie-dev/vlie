// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `receivers` in `vlie-infer-kt-call`.


use vlie_resolve::ResolvedName;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;


use vlie_def::FieldScope;

/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.

/// Like [`member_property`], observing Kotlin API-version bounds for
/// `use_site`.
pub fn member_property_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_def::KotlinApiUseSite,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let field =
        crate::resolve::select_field_on_receiver_for_use(ctx, receiver, name, scope, use_site)?;
    let resolved = ResolvedName::Extension {
        receiver: field.owner,
        member_index: field.member_index,
    };
    Some((resolved, field.ty))
}

