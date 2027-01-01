// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code completion, override insertion, and inline suggestions
//! (SPC-0300).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Schema completion and definition use the typed generated property and its source anchor. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-ide-tests/tests/it/dataframe.rs::dataframe_schema_column_completion_and_navigation` |
//! | Cursor recovery within a method agrees with a full placeholder parse. | a pure data structure or algorithm | REQ-8758 | `tests/crates/vlie-ide-tests/tests/it/completion_cursor_parse_contract.rs::marker_splice_matches_whole_cursor_parse` |

pub mod completion;

pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion, completion,
    inline_suggestion, override_insertion,
};

use vlie_ide_declaration_rendering::render;
use vlie_ide_signature as signature;
use vlie_ide_source_generation::{formatting, member_stub};
use vlie_ide_symbol_search::importable;
use vlie_ide_symbol_search::workspace_symbols;
use {
    vlie_ide_symbol_queries::identifier as rename,
    vlie_ide_symbol_queries::{
        access, callables, cursor_scope, expression_types, implementation, structure, symbol,
    },
};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}
