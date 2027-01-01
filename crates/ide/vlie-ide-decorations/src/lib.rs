// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints, inline values, code lenses, and document colors.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A picked color changes the values alone and keeps names, comments and layout. | a pure data structure or algorithm | REQ-9845 | `tests/crates/vlie-ide-tests/tests/it/view_colors.rs::a_presentation_keeps_what_stands_between_the_arguments` |

#[cfg(test)]
use vlie_test_support as _;

pub mod colors;
pub mod inlay_hints;
pub mod inline_values;
pub mod lenses;

use vlie_ide_declaration_rendering::{hover, library, render};
use vlie_ide_invalidation::declarations;
use vlie_ide_symbol_queries::navigation::Destination;
use vlie_ide_symbol_queries::{document, implementation, references, semantic, symbol};

pub(crate) mod navigation {
    pub use vlie_ide_declaration_rendering::library::destination_in;
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub(crate) mod structure {
    pub use vlie_ide_symbol_queries::structure::*;
}

/// Size editor decoration memo capacities for the workspace budget.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        inlay_hints::set_memo_capacity(db, cap);
        lenses::set_memo_capacity(db, cap);
    }
}
