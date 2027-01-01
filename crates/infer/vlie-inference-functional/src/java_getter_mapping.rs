// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Matches Java getter methods to properties and compares their types.

use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::JavaProperty;
/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
use vlie_inference_context::state::JavaPropertyAccessor as Accessor;
use vlie_inference_type_attribution::java_accessor_type_checks::is_direct_read_accessor;
use vlie_inference_type_attribution::java_accessor_type_checks::same_type_bounded;

/// Property for getter.
pub fn property_for_getter<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    name: &str,
    getter: Accessor<'db>,
) -> JavaProperty<'db> {
    let (owner, index) = getter.member;
    let direct = getter.candidate.method_name == name
        && ctx
            .type_decl(owner)
            .member(ctx.db, index)
            .is_some_and(|member| is_direct_read_accessor(ctx, owner, &member));
    JavaProperty {
        receiver,
        name: name.into(),
        direct,
        getter,
    }
}

/// Whether `a` and `b` are one type to kotlinc's `equalTypes`: a type whose
/// nullness Java leaves open equals the type of either nullness, at any depth,
/// and a mapped class equals its Kotlin side. A type that didn't resolve may
/// be either.
pub fn same_type<'db>(ctx: &InferenceContext<'db>, a: Type<'db>, b: Type<'db>) -> bool {
    same_type_bounded(ctx, a, b, 0)
}
