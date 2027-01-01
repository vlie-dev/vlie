// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST-to-HIR lowering, class initialization parts, detached lowering,
//! and syntax site recording for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;
#[cfg(test)]
use vlie_declarations_kotlin as _;
#[cfg(test)]
use vlie_extension_declarations as _;

pub(crate) use vlie_hir_model::*;

pub mod lower;

pub use lower::annotations::lower_on_kotlin;
pub use lower::class_init::{self, class_init_parts};
pub use lower::detached::{
    lower_detached_kotlin_function, lower_kotlin_default, lower_kotlin_member,
};
pub use lower::lower_kotlin::{
    self, implicit_return_anchor, lower_context_params, lower_function_body, lower_params,
    lower_script_statements,
};
