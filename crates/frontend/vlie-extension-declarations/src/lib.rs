// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extension ABI declaration adapter, API model projection, and Kotlin
//! serialization declaration synthesis for the Vlie platform.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `crates/frontend/vlie-extension-declarations/src/extensions/tests.rs::host_cancellation_propagates_through_declarations` |

#[cfg(test)]
use vlie_test_support as _;

pub(crate) use vlie_declarations_kotlin::{source_alias_item, type_aliases};

pub mod api_declarations;
pub mod api_model;
pub mod extensions;
pub mod serialization;

pub use api_declarations::{alias_declaration, class_declaration, declared_member_declaration};

inventory::submit! {
    vlie_declaration_index::SourceDeclarationsPort {
        source_declarations: extensions::source_declarations,
    }
}
