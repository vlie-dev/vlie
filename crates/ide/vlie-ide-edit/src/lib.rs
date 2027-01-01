// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editing primitives: transactions (SPC-0350), formatting, on-type
//! indentation, imports, member stubs, overrides, and fix-provider
//! contracts.
//!
//! IDE editing primitives: validated refactoring transactions, formatting,
//! on-type formatting, import editing, member-stub generation, override
//! annotation insertion, type syntax writing, and code-action contracts.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Ordering an import block never drops code or a comment, nor hands a comment to another import. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-tests/tests/it/edit_imports.rs::a_comment_after_the_last_import_stops_organize` |
//! | An import that moves takes the comment on its line along. | a pure data structure or algorithm | REQ-1442 | `tests/crates/vlie-ide-tests/tests/it/edit_imports.rs::a_repathed_import_takes_its_comment_along` |
//! | An added import leaves each comment of the block with its import. | a pure data structure or algorithm | REQ-9934 | `tests/crates/vlie-ide-tests/tests/it/edit_import_comments.rs::an_added_import_leaves_each_comment_with_its_import` |
//! | Transaction target reservation unifies Windows verbatim, ordinary, and drive-case spellings while keeping relative paths distinct. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-tests/tests/it/transaction_target_spellings.rs::validate_targets_handles_windows_verbatim_moves_and_cross_spelling_collisions` |
//! | A transaction with two entries for one file is refused. | a pure data structure or algorithm | REQ-9919 | `tests/crates/vlie-ide-tests/tests/it/edit_transactions.rs::two_entries_of_one_file_are_refused` |
//! | An override stub writes the inherited signature as the overriding class and its language read it. | a pure data structure or algorithm | REQ-8774 | `tests/crates/vlie-ide-tests/tests/core/member_stub_tests.rs::a_method_type_parameter_does_not_capture_a_type_argument` |

#[cfg(test)]
use vlie_test_support as _;

pub mod add_override;
pub mod code_action_api;
pub mod diagnostic_correspondence;
pub mod formatting;
pub mod importable;
pub mod imports;
pub mod member_stub;
pub mod on_type;
pub mod replace_text;
pub mod transaction;
pub mod types;

use code_action_api as fixes;
use vlie_ide_declaration_rendering::{library, render};
use vlie_ide_symbol_search::workspace_symbols;
use {
    vlie_ide_symbol_queries::identifier as rename,
    vlie_ide_symbol_queries::{access, cursor_scope, document, implementation, references, symbol},
};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal refactor bridge exposing `types` and `change_signature::Refusal`
/// for edit modules that reference `crate::refactor::*`.
pub(crate) mod refactor {
    pub use crate::types;
    /// Re-export of [`crate::code_action_api::Refusal`] under its original path.
    pub mod change_signature {
        pub use crate::code_action_api::Refusal;
    }
}

pub use formatting::{FormatOptions, IndentStyle, format, format_range};
pub use imports::import_transaction;
pub use member_stub::MemberStub;
