// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `property` in `vlie-infer-kt-call`.

use vlie_salsa::TypeId;

use vlie_infer_ctx::context::InferenceContext;

/// The property whose value or accessor the body under inference is.

/// Whether member `index` of `owner` is a property with an explicit backing
/// field, which an assignment in its class initializes whatever type the
/// property declares.
pub fn has_explicit_field<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> bool {
    vlie_infer_kt_lookup::extension_property::source_property(ctx, owner, index)
        .is_some_and(|(.., property)| property.explicit_field.is_some())
}
