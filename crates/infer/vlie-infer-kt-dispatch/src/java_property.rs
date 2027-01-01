// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `java_property` in `vlie-infer-kt-dispatch`.

use vlie_infer_kt_call::java_property::JavaPropertyOps as _;
use vlie_hir::ExprId;

use vlie_infer_ctx::context::InferenceContext;


/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
use vlie_infer_ctx::state::JavaProperty;

/// Record that the call `expr` calls the value of `property`: it resolves to
/// a call of the getter, whose type the body then reads.
pub fn call_value<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    property: &JavaProperty<'db>,
) {
    property.use_getter(ctx, expr);
    ctx.java_property_calls.insert(expr);
}

