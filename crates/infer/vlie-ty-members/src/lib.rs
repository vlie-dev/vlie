// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member parameter resolution, erasure, functional interface shapes, inline
//! argument classification, and DataFrame schema properties.

#[cfg(test)]
use vlie_test_support as _;

/// Kotlin `inline` function argument classification.
pub mod inline_argument;
/// Generated DataFrame schema properties.
pub mod schema_properties;

pub use vlie_ty_subtype::functional::{self, is_functional_interface};
pub use vlie_ty_subtype::member_parameters::{
    self, MemberParameters, MemberRef, adapt_member_type, clash_parameters, erased_parameter_names,
    erased_parameter_names_given, implementation_return_substitutable, kotlin_member_type,
    member_field_type, member_parameters, member_throws, method_type_param_names,
    parameter_erasure, parameter_erasure_name, potentially_ambiguous, resolve_member_type_ref,
    same_parameter_erasures, type_variable_parameters,
};
pub use vlie_ty_subtype::subtype_checker::undeclared_jvm_interfaces;
pub use inline_argument::{InlineCallee, inline_argument_is_transparent, inline_argument_kind};
pub use schema_properties::schema_properties;
