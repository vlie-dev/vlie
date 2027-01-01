// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code completion, override insertion, and inline suggestions
//! (SPC-0300).

#[cfg(test)]
use vlie_test_support as _;

pub mod completion;

pub use completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, OverrideInsertion, completion,
    inline_suggestion, override_insertion,
};

use {
    vlie_ide_symbol_queries::{access, callables, cursor_scope, expression_types, implementation, structure, symbol},
    vlie_ide_symbol_queries::identifier as rename,
};
use vlie_ide_edit::{formatting, importable, member_stub};
use vlie_ide_declaration_rendering::render;
use vlie_ide_signature as signature;
use vlie_ide_symbol_search::workspace_symbols;

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}
