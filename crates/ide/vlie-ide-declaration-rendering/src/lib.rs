// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source and binary declaration rendering, attached library documents
//! and documentation, hover, library-aware destinations, and owned API
//! type presentation.

#[cfg(test)]
use vlie_test_support as _;

pub mod api_types;
pub mod documentation_targets;
pub mod hover;
pub mod library;
pub mod render;

use vlie_ide_symbol_queries::{document, expression_types, implementation, semantic, symbol};
#[cfg(test)]
use vlie_ide_symbol_queries::{callables, references};

pub(crate) mod structure {
    pub use vlie_ide_symbol_queries::structure::*;
}

#[cfg(test)]
pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

pub(crate) mod navigation {
    pub use crate::library::destination;
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub use hover::{HoverResult, LinkUri, hover, hover_linked, symbol_hover};
pub use vlie_ide_symbol_queries::navigation::Destination;

/// Size declaration documentation and library rendering memo capacities.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        hover::set_memo_capacity(db, cap);
        library::set_memo_capacity(db, cap);
    }
    if let Some(cap) = budget.capacity(512, 32) {
        library::set_parameter_memo_capacity(db, cap);
    }
}
