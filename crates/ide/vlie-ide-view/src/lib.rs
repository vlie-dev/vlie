// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only IDE views: library documents, rendering, hover, signature help,
//! inlay hints, inline values, code lenses, colors, workspace symbols,
//! targets, and full-text search.

#[cfg(test)]
use vlie_test_support as _;

pub mod colors;
pub mod hierarchy_calls;
pub mod hover;
pub mod inlay_hints;
pub mod inline_values;
pub mod lenses;
pub mod library;
pub mod navigation_ext;
pub mod render;
pub mod sig_helpers;
pub mod signature;
pub mod structure_links;
pub mod target;
pub mod text_search;
pub mod workspace_symbols;

use vlie_ide_core::{
    access, callables, cursor_scope, declarations, document, expression_types, implementation,
    range_tree, references, scope, semantic, spelling, symbol, type_text,
};

/// Internal structure bridge combining `vlie_ide_core::structure` with
/// `structure_links`.
pub(crate) mod structure {
    pub use crate::structure_links::*;
    pub use vlie_ide_core::structure::*;
}

/// Internal hierarchy bridge combining `vlie_ide_core::hierarchy` with
/// `navigation_ext` hierarchy items and calls.
pub(crate) mod hierarchy {
    pub use vlie_ide_core::hierarchy::*;
}

/// Internal moniker bridge combining `vlie_ide_core::moniker` with
/// `navigation_ext::library_moniker`.
pub(crate) mod moniker {
    pub use vlie_ide_core::moniker::*;
}

/// Internal navigation bridge combining `vlie_ide_core::navigation` with
/// `navigation_ext::{definition, destination, destination_in}`.
pub(crate) mod navigation {
    pub use crate::navigation_ext::{destination, destination_in};
    pub use vlie_ide_core::navigation::*;
}

pub use hover::{HoverResult, LinkUri, hover, hover_linked, symbol_hover};
pub use navigation_ext::{
    Call, callable_item, declaration, definition, destination, incoming_calls, library_moniker,
    outgoing_calls, type_definition, type_item,
};
pub use signature::{Signature, SignatureHelp, signature_help};
pub use text_search::{TextMatch, TextSearch, TextSearchError, text_search};
pub use vlie_ide_core::navigation::Destination;
pub use vlie_ide_core::structure::SymbolKind;
pub use workspace_symbols::{
    FileSymbol, FileSymbols, FoundSymbol, LibrarySymbol, SymbolMatches, all_symbol_matches,
    file_symbols, symbol_matches, workspace_symbols,
};

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        hover::set_memo_capacity(db, cap);
        library::set_memo_capacity(db, cap);
        inlay_hints::set_memo_capacity(db, cap);
        lenses::set_memo_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(512, 32) {
        library::set_parameter_memo_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(32, 2) {
        workspace_symbols::set_memo_capacity(db, cap);
    }
}

#[cfg(test)]
#[path = "../../../../tests/crates/vlie-service-tests/tests/it/library_jar.rs"]
mod library_jar;
#[cfg(test)]
#[path = "../../vlie-service/src/test_jar.rs"]
mod test_jar;
