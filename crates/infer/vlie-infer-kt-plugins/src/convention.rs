// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `convention` in `vlie-infer-kt-plugins`.

use vlie_hir::ExprId;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_kt_call::delegate::extension_result;
use vlie_infer_kt_dispatch::operator_selection::{is_operator, operator_extension};

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_infer_java_func::receivers::member_classes`]).

/// Whether an operator extension `name` without parameters in scope at `at`
/// takes `receiver`, a value that can be null.
pub fn extension_takes<'db>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> bool {
    crate::call::extensions_in_scope(ctx, at, name, receiver)
        .iter()
        .filter(|found| is_operator(ctx, found))
        .filter_map(|found| operator_extension(ctx, found))
        .any(|found| found.takes_arity(1) && extension_result(ctx, &found, receiver).is_some())
}

