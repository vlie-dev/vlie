// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw workspace type lookup, Kotlin file facades, and source callable
//! tables.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A Kotlin facade takes a name no class has. | pure data structure or algorithm | REQ-9913 | `tests/crates/vlie-declaration-tests/tests/it/type_index_api/workspace_types.rs::a_facade_takes_a_name_no_class_has` |
//! | The members of a package are those the reader sees. | pure data structure or algorithm | — | `tests/crates/vlie-declaration-tests/tests/it/type_index_api/source_callables.rs::package_members_are_those_the_reader_sees` |
//! | A declaration records its kind, place and visibility. | pure data structure or algorithm | REQ-2527 | `tests/crates/vlie-declaration-tests/tests/it/type_index_api/source_callables.rs::a_declaration_records_its_kind_place_and_visibility` |
//! | An edit rebuilds only the tables its declarations are in. | incremental recomputation | — | `tests/crates/vlie-declaration-tests/tests/it/type_index_api/source_callables.rs::an_edit_rebuilds_the_tables_its_declarations_are_in` |
//! | Live, stored and shared trees give the same tables. | pure data structure or algorithm | REQ-9895 | `tests/crates/vlie-declaration-tests/tests/it/type_index_api/stored_trees.rs::live_stored_and_shared_trees_give_the_same_tables` |

mod source_callables;
mod source_facades;
mod workspace_types;

pub use source_callables::{
    SourceCallable, SourceTopLevel, SourceTypeAlias, source_callables_in, source_callables_named,
    source_callables_without_receiver, source_declares_top_level_under, source_files_for_facade,
    source_members_in_unit, source_package_aliases, source_package_members,
};
pub use source_facades::{source_facade, source_facade_name, source_facade_parts_for_file};
pub use workspace_types::{TypeIndex, workspace_type_index};
