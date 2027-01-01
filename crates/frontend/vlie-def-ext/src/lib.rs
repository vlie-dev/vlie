// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extension ABI declaration adapter, API model projection, and Kotlin
//! serialization declaration synthesis for the Vlie platform.

#[cfg(test)]
use vlie_test_support as _;

pub(crate) use vlie_def_kotlin::{source_alias_item, type_aliases};
pub(crate) use vlie_def_model::*;

pub mod api_declarations;
pub mod api_model;
pub mod extensions;
pub mod serialization;

pub use api_declarations::{alias_declaration, class_declaration, declared_member_declaration};

inventory::submit! {
    vlie_def_model::SourceDeclarationsPort {
        source_declarations: extensions::source_declarations,
    }
}
