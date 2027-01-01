// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-document definition, declaration and hierarchy targets, call
//! hierarchy, document links, and target parsing.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Java and Kotlin position targets round-trip CR, CRLF and Unicode scalar coordinates. | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/target.rs::position_targets_follow_cr_and_unicode_boundaries` |
//! | Declaration targets uniquely round-trip or list every match | a pure data structure or algorithm | REQ-0723, REQ-0724, REQ-0725 | `tests/crates/vlie-ide-tests/tests/it/target.rs::java_targets_round_trip_and_disambiguate` |
//! | Kotlin top-level declarations resolve through package and facade names | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-ide-tests/tests/it/target.rs::kotlin_package_and_facade_targets_agree` |
//! | Duplicate qualified declarations have distinct file targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/target.rs::duplicate_qualified_names_have_independent_file_targets` |
//! | Fields and extension properties have independent targets | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/target.rs::library_field_and_record_accessor_targets_round_trip` |
//! | Library Kotlin package names and multi-file facades agree | a pure data structure or algorithm | REQ-0726 | `tests/crates/vlie-ide-tests/tests/it/target.rs::kotlin_library_package_and_multifile_facade_targets_agree` |
//! | Records, escaped names, and extension properties resolve | a pure data structure or algorithm | REQ-0724, REQ-0725 | `tests/crates/vlie-ide-tests/tests/it/target.rs::source_records_and_extension_properties_have_distinct_targets` |
//! | Library overload targets round-trip | a pure data structure or algorithm | REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/target.rs::binary_library_targets_round_trip` |
//! | Type definition resolves multidimensional arrays, top-level/inferred Kotlin declarations, and body-class fields without enclosing-expression shadowing. | a pure data structure or algorithm | REQ-8607 | `tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs::type_definition_handles_multidimensional_arrays_and_top_level_kotlin` |
//! | Default-package library targets emit no leading slash and library-index fallback filters workspace duplicates deterministically. | a pure data structure or algorithm | REQ-0723, REQ-0724 | `tests/crates/vlie-ide-tests/tests/it/target.rs::default_package_target_has_no_leading_slash_form` |
//! | Expect/actual and definition navigation deduplicate shared targets while preserving order. | a pure data structure or algorithm | REQ-8608, REQ-9834 | `tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs::expect_actual_navigation_deduplicates_shared_source_set_views` |

#[cfg(test)]
use vlie_test_support as _;

pub mod hierarchy_calls;
pub mod navigation_ext;
pub mod structure_links;
pub mod target;

use vlie_ide_declaration_rendering::{library, render};
use vlie_ide_symbol_queries::{
    document, range_tree, references, semantic, symbol,
};

pub(crate) mod hierarchy {
    pub use vlie_ide_symbol_queries::hierarchy::*;
}

pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}

pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

pub use vlie_ide_symbol_queries::navigation::Destination;
use vlie_ide_symbol_queries::structure::SymbolKind;
