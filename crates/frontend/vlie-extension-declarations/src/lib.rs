// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runtime-neutral ExtensionHost declaration adapter, API model, and
//! Kotlin serialization synthesis.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Cancellation from an extension host propagates through declaration queries and permits retry. | concurrency or cancellation | — | `tests/crates/vlie-declaration-tests/tests/it/java_extension_host_contract.rs::host_cancellation_propagates_through_declarations` |
//! | An edit in a body runs no reader of an extension query again. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/it/query_reruns.rs::a_reader_of_the_extension_queries_runs_again_for_a_changed_input_alone` |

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
