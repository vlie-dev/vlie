// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Extraction refactorings and expression selection.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Extracting an expression introduces a nonconflicting local before the enclosing statement. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-extract-tests/tests/it/extract_local.rs::extracts_before_statement_and_avoids_existing_name` |
//! | Equivalent literal arithmetic or local reads share one binding unless separated by a write barrier. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-extract-tests/tests/it/extract_local.rs::local_read_occurrences_are_separated_by_writes` |
//! | Compile-time constant operands that affect Java narrowing or string identity stay constant. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-extract-tests/tests/it/extract_local/constants.rs::an_operand_of_a_narrowed_constant_stays_one` |
//! | Extracting an expression preserves surrounding and internal comments. | a pure data structure or algorithm | REQ-1442 | `tests/crates/vlie-ide-extract-tests/tests/it/extract_local.rs::extraction_preserves_internal_and_surrounding_comments` |
//! | Unwritable Java types use `var` only at a supported Java release with `use_var` enabled. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-extract-tests/tests/it/extract_local.rs::var_is_only_available_for_an_unwritable_type_at_a_supported_release` |

pub mod refactor {
    pub mod extract;
    mod selection;

    pub use extract::ExtractLocal;
    use vlie_ide_parameter_edits::change_signature;
    use vlie_ide_source_generation::types;
}

use vlie_ide_edit::{formatting, transaction};
use vlie_ide_symbol_queries::{cursor_scope, expression_types, implementation, navigation};
