// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod assign_operator;
mod assign_plugin;
mod bare_call;
mod bare_type;
mod branch_join;
mod branches;
mod call;
mod callable_ref;
mod candidate;
mod captured_type;
mod checked;
mod class_facts;
mod class_ref;
mod contract_returns;
mod contracts;
mod convention;
mod dataframe;
pub use dataframe::dataframe_enabled;
mod delegate;
mod deprecation;
mod drive;
mod dsl_scope;
mod entry;
mod equality;
mod expr;
mod extension;
mod extension_property;
mod final_fields;
mod flow;
mod func;
mod function_throws;
mod functional;
mod guard_assign;
mod identity;
mod implicit_calls;
mod implicit_it;
mod integer_literal;
mod invoke;
mod java_argument;
mod java_call;
mod java_property;
mod kind_check;
mod kotlin_call;
mod lambda_values;
mod lint;
mod loops;
mod mapped_members;
mod moved_calls;
mod named_arguments;
mod narrow_places;
mod new_overload;
mod nullable_inference;
mod operator_call;
mod operator_report;
mod operator_selection;
mod overload;
mod pcla;
mod processor_facts;
mod property;
mod receiver_bounds;
mod receivers;
mod resolve;
mod serial_access;
mod setter_access;
mod solve;
mod switch_labels;
mod unstable_smartcast;
mod when_facts;

#[cfg(test)]
mod tests;

pub(crate) use call::substitute_solved_infer_vars;
pub(crate) use call::{DiamondSelection, extensions_in_scope, owner_is_java};
pub(crate) use candidate::Candidate;
pub(crate) use captured_type::{captured_subjects, is_captured_when_subject};
pub(crate) use checked::check_exceptions;
pub use convention::{for_loop_takes, operator_functions};
pub(crate) use deprecation::check_deprecated_uses;
pub(crate) use dsl_scope::check_dsl_scopes;
pub(crate) use entry::{omitted_result_type, walk_body};
pub(crate) use equality::{Equality, equal_type_facts};
pub use extension::{
    ExtensionKind, ExtensionOverload, ImplicitReceivers, callables_applicable_to_call,
    extension_overloads, extensions_accepting, implicit_receivers_at,
};
pub(crate) use final_fields::check_final_field_assignments;
pub(crate) use func::extract_sam_signature;
pub(crate) use func::{ReferenceSite, ReferencedMethod};
pub use function_throws::function_type_throws;
pub(crate) use guard_assign::check_guard_assignments;
pub(crate) use identity::check_requires_identity;
pub(crate) use implicit_calls::{block_value, record_implicit_return_calls};
pub(crate) use implicit_it::ImplicitIt;
pub(crate) use java_argument::walk_java_argument;
pub(crate) use java_property::JavaProperty;
pub(crate) use kind_check::check_unexpected_type;
pub(crate) use lint::check_lints;
pub(crate) use moved_calls::moved_calls;
pub use named_arguments::kotlin_value_parameters;
pub(crate) use named_arguments::nameable_parameters;
pub(crate) use narrow_places::{resolve_fact_target, resolve_narrow_target};
pub(crate) use new_overload::lost_calls;
pub(crate) use operator_call::convention_argument;
pub(crate) use overload::{ReceiverSelection, explicit_type_arg_types};
pub(crate) use pcla::{Pcla, complete_body_variables};
pub(crate) use property::typing_body;
pub(crate) use receivers::Reached;
pub(crate) use resolve::project_invocation_captures;
pub(crate) use serial_access::check_serializable_access;
pub(crate) use solve::NestedCall;
pub(crate) use switch_labels::check_switch_labels;
pub(crate) use unstable_smartcast::settle_for_target;

/// The capture of `ty`, the type of the Java expression `id`, identified by
/// that expression (ADR-0610).
pub(crate) fn capture_at_expression<'db>(
    ctx: &crate::context::InferenceContext<'db>,
    id: vlie_hir::ExprId<'db>,
    ty: vlie_types::Type<'db>,
) -> vlie_types::Type<'db> {
    resolve::capture_java_type(
        ctx,
        ty,
        vlie_types::CaptureSite::Expression(id.into_raw().into_u32()),
    )
}
