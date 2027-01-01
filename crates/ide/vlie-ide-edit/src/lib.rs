// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editing primitives: transactions (SPC-0350), formatting, on-type
//! indentation, imports, member stubs, overrides, and fix-provider
//! contracts.
//!
//! IDE editing primitives: validated refactoring transactions, formatting,
//! on-type formatting, import editing, member-stub generation, override
//! annotation insertion, type syntax writing, and code-action contracts.

#[cfg(test)]
use vlie_test_support as _;

pub mod add_override;
pub mod fix_api;
pub mod formatting;
pub mod importable;
pub mod imports;
pub mod member_stub;
pub mod on_type;
pub mod replace_text;
pub mod transaction;
pub mod types;

use fix_api as fixes;
use {
    vlie_ide_symbol_queries::{access, cursor_scope, document, implementation, references, symbol},
    vlie_ide_symbol_queries::identifier as rename,
};
use vlie_ide_declaration_rendering::{library, render};
use vlie_ide_symbol_search::workspace_symbols;

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal refactor bridge exposing `types` and `change_signature::Refusal`
/// for edit modules that reference `crate::refactor::*`.
pub(crate) mod refactor {
    pub use crate::types;
    /// Re-export of [`crate::fix_api::Refusal`] under its original path.
    pub mod change_signature {
        pub use crate::fix_api::Refusal;
    }
}

pub use formatting::{FormatOptions, IndentStyle, format, format_range};
pub use imports::import_transaction;
pub use member_stub::MemberStub;
