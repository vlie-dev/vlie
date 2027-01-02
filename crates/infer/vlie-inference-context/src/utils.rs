// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared low-level helpers on [`InferenceContext`], one private module for
//! each topic.

mod annotation_names;
mod captures;
mod enclosing_classes;
mod inference_variables;
mod members;
mod operators;
mod signature_scope;
mod type_parameters;
mod types;

pub use annotation_names::binary_annotation_matches;
pub use captures::{CaptureMode, capture_at_expression, capture_java_type, capture_kotlin_type};
pub use enclosing_classes::{
    declared_enclosing_classes, enclosing_class_type_with_identity_args, enclosing_owner_type_id,
    identity_class_type, implicit_receiver_candidates, inner_class_type,
};
pub(crate) use inference_variables::postponed_var_index;
pub use inference_variables::{
    record_postponed_bindings, replace_infer_vars, substitute_solved_infer_vars,
    type_contains_any_postponed,
};
pub(crate) use members::sorted_functions;
pub use members::{
    called_member, is_class_static_value, member_function, member_is_value, source_function,
};
pub use operators::{Receives, binary_convention, convention_argument};
pub use signature_scope::{in_scope_type_param_names, resolve_inner_signature_type};
pub use type_parameters::{
    is_self_bounded_type_param, resolve_type_param_bound_types, substitute_type_params,
    supertypes_fully_resolved,
};
pub use types::{
    has_unprintable_type, is_never, is_string, java_class_type, java_get_class_type,
    java_lang_type, number, object_type, string_type, unboxed_primitive, unboxed_primitive_infer,
    well_known_type_id,
};

use vlie_hir_queries::ExprId;
use vlie_salsa::TypeId;
use vlie_type_model::InferTy;

use crate::context::InferenceContext;

/// Whether the file under inference is Java (vs. Kotlin).
pub fn is_java(ctx: &InferenceContext<'_>) -> bool {
    matches!(ctx.file_import_map.language, vlie_core::Language::Java)
}

/// Whether `owner` is declared in Java, in source or on the classpath.
pub fn owner_is_java(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> bool {
    vlie_declaration_index::declaring_language(ctx.db, ctx.view, owner)
        == Some(vlie_salsa::Language::Java)
}

/// Whether `expr` was made by lowering with no source of its own, as the `!`
/// of a loop's `if (!cond) break` test is.
pub fn is_synthetic(ctx: &InferenceContext<'_>, expr: ExprId<'_>) -> bool {
    ctx.bwsm
        .source_map
        .expr_source(expr)
        .is_none_or(|ptr| ptr.is_none())
}

/// Forget what an earlier typing of the call `expr_id` inferred, and note
/// that a Kotlin one is typed against a target.
pub fn begin_call<'db>(ctx: &mut InferenceContext<'db>, expr_id: ExprId<'db>) {
    ctx.inferred_invocations.remove(&expr_id);
    ctx.in_progress.call_candidates.remove(&expr_id);
    ctx.in_progress.refused_call_candidates.remove(&expr_id);
    ctx.in_progress.reported_calls.remove(&expr_id);
    ctx.call_contract_narrowings.remove(&expr_id);
    if ctx.record_lowering_facts {
        ctx.in_progress.invocations.remove(&expr_id);
        ctx.kotlin_invocations.remove(&expr_id);
        ctx.intrinsic_signatures.remove(&expr_id);
        ctx.call_arg_targets.remove(&expr_id);
        ctx.in_progress.method_type_args.remove(&expr_id);
    }
    if !is_java(ctx) && matches!(ctx.current_expected(), Some(InferTy::Resolved(_))) {
        ctx.targeted_calls.insert(expr_id);
    }
}

/// The upper bound of a wildcard at the owner's type-parameter position.
/// All declared bounds participate; the default is `Object` in Java and
/// `Any?` for an unbounded Kotlin declaration in Kotlin mode. The receiver's
/// own arguments substitute into the declared bounds without recursively
/// expanding self-bounded parameters.
pub use captures::star_capture_bound_in_mode;
