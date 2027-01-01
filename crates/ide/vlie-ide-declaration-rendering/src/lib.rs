// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source and binary declaration rendering, attached library documents
//! and documentation, hover, library-aware destinations, and owned API
//! type presentation.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Unfinished documentation markup is read to its end and keeps its text. | a pure data structure or algorithm | REQ-8768 | `tests/crates/vlie-ide-tests/tests/it/view_documentation.rs::unfinished_markup_ends` |
//! | The searches for the end of markup read a comment a bounded number of times. | a pure data structure or algorithm | REQ-8768 | `crates/ide/vlie-ide-declaration-rendering/src/hover/documentation/tests.rs::malformed_markup_is_read_a_bounded_number_of_times` |
//! | An archive's source file is read no further than the limit. | an error path that no source file can reach | REQ-9874 | `crates/ide/vlie-ide-declaration-rendering/src/library/tests.rs::an_endless_source_file_is_not_read` |
//! | Replacing a library source attachment refreshes the documentation. | incremental recomputation | REQ-8490 | `tests/crates/vlie-ide-tests/tests/it/view_library_signature_docs.rs::kotlin_facade_reads_source_file_and_attachment_changes` |
//! | A nested metadata alias has a location, target and deprecation annotation. | bytecode decoding | REQ-9920 | `crates/ide/vlie-ide-declaration-rendering/src/library/tests.rs::a_nested_library_type_alias_has_a_location_and_target` |
//! | A match in a library source names the document that shows the matched file, or none. | a pure data structure or algorithm | REQ-9874 | `crates/ide/vlie-ide-declaration-rendering/src/library/source_tests.rs::a_search_names_the_document_that_shows_the_matched_file` |
//! | A cancelled request stops between the entries of an archive. | concurrency or cancellation | REQ-9874 | `crates/ide/vlie-ide-declaration-rendering/src/library/source_tests.rs::a_cancelled_search_for_nested_classes_stops` |
//! | A rendered name is one its language can write, and leads back to its class. | bytecode decoding | REQ-9874 | `crates/ide/vlie-ide-declaration-rendering/src/library/name_tests.rs::a_nested_class_named_by_a_keyword_is_rendered_and_located` |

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
