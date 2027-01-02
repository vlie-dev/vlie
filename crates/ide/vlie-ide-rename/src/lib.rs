// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Symbol rename, file-move refactorings, and signature compatibility
//! checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A file move is refused where Java code could no longer name the class. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_file_moves.rs::a_move_that_hides_a_java_type_in_the_default_package_is_refused` |
//! | A file move is refused where a declaration that comes into reach changes what code means. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_file_moves/joined_tests.rs::a_move_that_forms_an_override_is_refused` |
//! | A file move looks up each destination once however many files move. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-ide-rename-tests/tests/it/file_move_work_contract.rs::a_cycle_of_moves_reads_each_move_once` |
//! | A file move is refused where Java code would lose access to a declaration. | a pure data structure or algorithm | REQ-9866 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_file_moves/effects_tests.rs::a_move_that_ends_package_access_is_refused` |
//! | Kotlin generic extension-property rename conflicts compare erased receiver bounds. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_kotlin_spelling.rs::kotlin_generic_extension_property_conflicts_by_erased_receiver` |
//! | A rename refuses a name under which a member would override, implement or hide one of a related class. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::a_method_takes_no_name_it_would_override_by` |
//! | An import that names a static through a subclass is a use of it and is renamed with it. | a pure data structure or algorithm | REQ-1455 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::an_inherited_static_renames_with_the_imports_of_a_subclass` |
//! | A renamed Java field may hide another field only where no use changes its meaning. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::a_field_hides_an_inherited_one_only_where_no_use_changes` |
//! | Rename validates primary identifiers before checking accessor overrides. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::invalid_name_rejected_before_accessor_override_check` |
//! | Class-file rename preserves Windows path separators when deriving the moved file name. | a pure data structure or algorithm | REQ-1440 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::class_file_rename_handles_windows_separator` |
//! | Rename shadowing refuses colliding enclosing locals while permitting disjoint sibling scopes. | a pure data structure or algorithm | REQ-1452 | `tests/crates/vlie-ide-rename-tests/tests/it/rename_public.rs::rename_shadowing_respects_nested_and_sibling_scopes` |

pub mod file_moves;
pub mod rename;

pub use rename::{RenameError, prepare_rename, rename};

use vlie_ide_edit::{formatting, imports, transaction};
use vlie_ide_source_generation::member_stub;
use vlie_ide_symbol_search::workspace_symbols;
use vlie_ide_text_search::text_search;
use {vlie_ide_declaration_rendering::hover, vlie_ide_navigation_targets::target};
use {
    vlie_ide_symbol_queries::{
        access, callables, cursor_scope, expression_types, implementation, range_tree, references,
        semantic, spelling, structure, symbol,
    },
    vlie_source_index::word_filter::may_spell,
};

/// Internal navigation bridge combining core and library-aware destinations.
pub(crate) mod navigation {
    pub use vlie_ide_symbol_queries::navigation::*;
}

/// Internal moniker bridge.
pub(crate) mod moniker {
    pub use vlie_ide_symbol_queries::moniker::*;
}
