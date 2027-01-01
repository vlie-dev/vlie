// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration target strings and navigation destinations, definition,
//! call hierarchy and documentation-link resolution.

#[cfg(test)]
use vlie_test_support as _;

pub mod hierarchy_calls;
pub mod navigation_ext;
pub mod structure_links;
pub mod target;

use vlie_ide_declaration_rendering::{library, render};
use vlie_ide_symbol_queries::{
    document, range_tree, references, semantic, symbol, type_text,
};

pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

pub(crate) mod navigation {
    pub use vlie_ide_declaration_rendering::library::destination;
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub use vlie_ide_symbol_queries::navigation::Destination;
use vlie_ide_symbol_queries::structure::SymbolKind;
