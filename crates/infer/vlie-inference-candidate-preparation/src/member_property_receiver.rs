// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the receiver that exposes a property member at the use site.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_declaration_types::FieldScope;

/// Like `member_property`, observing Kotlin API-version bounds for
/// `use_site`.
pub fn member_property_for_use<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    scope: FieldScope,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let field = crate::value_member_lookup::select_field_on_receiver_for_use(
        ctx, receiver, name, scope, use_site,
    )?;
    let resolved = ResolvedName::Extension {
        receiver: field.owner,
        member_index: field.member_index,
    };
    Some((resolved, field.ty))
}
