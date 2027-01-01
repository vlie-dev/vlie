// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST-to-HIR lowering, field initialization lowering, detached
//! expression lowering, and syntax site recording for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;

pub(crate) use vlie_hir_model::*;

pub mod lower;

pub use lower::annotations::lower_on_java;
pub use lower::detached_java::lower_detached_java_expression;
pub use lower::java_field_init::{FieldInitBody, JavaFieldInitLowering};
pub use lower::lower_java::{
    self, FieldInit, lower_default_constructor, lower_enum_constant, lower_field_initializer,
    lower_function_body, lower_params,
};
