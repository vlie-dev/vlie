// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Symbol rename, file-move refactorings, and signature compatibility
//! checks.

#[cfg(test)]
use vlie_test_support as _;

pub mod file_moves;
pub mod rename;

pub use rename::{RenameError, prepare_rename, rename};

use {
    vlie_ide_symbol_queries::{access, callables, cursor_scope, expression_types, implementation, range_tree, references, semantic, spelling, structure, symbol},
    vlie_source_index::word_filter::may_spell,
};
use vlie_ide_edit::{formatting, imports, member_stub, transaction};
use {
    vlie_ide_declaration_rendering::hover,
    vlie_ide_navigation_targets::target,
};
use vlie_ide_symbol_search::workspace_symbols;
use vlie_ide_text_search::text_search;

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

/// Internal hierarchy bridge.
pub(crate) mod hierarchy {}
