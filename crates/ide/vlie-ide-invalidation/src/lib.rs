// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration fingerprints, dependency closures, affected-file
//! selection, and portable index representation.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A component's fingerprint changes with exactly the nodes it reaches, in one pass with no sort. | a pure data structure or algorithm | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/dependency_condensation.rs::a_fingerprint_follows_exactly_what_a_node_reaches` |
//! | Extension content and activation changes invalidate usage fingerprints. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/core_declaration_hashes.rs::an_extension_changes_the_fingerprint` |
//! | Types named by extensions or their configuration invalidate all dependent usage fingerprints. | incremental recomputation | REQ-8305 | `tests/crates/vlie-ide-tests/tests/it/core_declaration_hashes.rs::extension_named_declarations_are_implicit_dependencies` |
//! | The per-declaration hashes change exactly when the file's hash does, and name what changed. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs::an_edit_changes_the_hashes_of_what_it_declares` |
//! | Declarations are listed in source order, so moving one changes the list as it changes the file's hash. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs::declarations_are_listed_in_source_order` |
//! | The idle flush of the memo budget evicts the per-declaration hashes. | incremental recomputation | — | `tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs::a_memo_flush_evicts_the_hashes` |
//! | An import counts for the declarations that spell the name it binds. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs::an_import_counts_for_the_declarations_that_use_it` |
//! | A body edit keeps a file's per-declaration hashes and a signature edit replaces them. | incremental recomputation | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_each_declaration.rs::an_edit_in_one_database_hashes_the_new_text` |
//! | A caller depends on a changed signature, and no file on a changed block body. | incremental recomputation | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents.rs::a_caller_depends_on_a_signature_and_not_on_a_body` |
//! | A changed declaration is found by every name another file can spell it by. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/spellings.rs::a_declaration_is_found_by_each_of_its_spellings` |
//! | Name widening reaches transitive workspace subtypes. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_subtypes` |
//! | SAM parameter widening reaches lambda callers through JVM spellings. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_functional_interface_parameters` |
//! | Projected setters inherit functional-interface parameter bounds from their class. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_generic_projected_setter_parameters` |
//! | Projected JVM setters reach lambda callers through their parameter types. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_projected_setter_parameters` |
//! | Deleting a SAM reaches callers through Kotlin aliases. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_deleted_interfaces_through_aliases` |
//! | Delegated properties propagate inferred types through convention names. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_delegated_inferred_types` |
//! | Inferred Kotlin declarations propagate through the name worklist. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_follows_inferred_types` |
//! | SAM parameter and inferred-type routes compose. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_composes_parameter_and_inferred_routes` |
//! | Cyclic hierarchies and mutually inferred declarations reach a fixed point. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_terminates_on_cycles` |
//! | A changed declaration that syntax reaches without a word asks for the whole workspace. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents.rs::a_declaration_reached_by_syntax_takes_the_whole_workspace` |
//! | A deep supertype chain uses no stack, and a coverage question about it ends early. | a pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-ide-tests/tests/it/dependency_condensation.rs::a_deep_chain_uses_no_stack_and_no_unbounded_walk` |
//! | Outer SAM type-parameter widening respects lexical shadowing and chained enclosing bounds. | a pure data structure or algorithm | REQ-0734 | `tests/crates/vlie-ide-tests/tests/it/core_dependents/widening.rs::widening_respects_shadowed_and_chained_enclosing_sam_bounds` |

#[cfg(test)]
use vlie_test_support as _;

pub mod declarations;
pub mod dependencies;
pub mod dependents;
pub mod portable;

pub use declarations::{DeclarationHash, file_declaration_hash};
pub use dependents::{ChangedFile, Dependents, WholeWorkspaceReason, dependent_files};

/// Size declaration-fingerprint memos for the workspace budget.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        declarations::set_memo_capacity(db, cap);
    }
}
