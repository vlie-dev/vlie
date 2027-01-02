// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Identifies properties that expose a field declared explicitly in source.

use vlie_salsa::TypeId;

use vlie_inference_context::context::InferenceContext;

/// Whether member `index` of `owner` is a property with an explicit backing
/// field, which an assignment in its class initializes whatever type the
/// property declares.
pub(crate) fn has_explicit_field<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> bool {
    vlie_inference_overload_applicability::source_extension_property::source_property(
        ctx, owner, index,
    )
    .is_some_and(|(.., property)| property.explicit_field.is_some())
}
