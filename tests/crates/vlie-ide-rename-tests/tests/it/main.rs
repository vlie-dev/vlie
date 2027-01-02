// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for symbol rename and file-move refactorings.

use vlie_test_support as _;

mod file_move_physical_contract;
mod file_move_work_contract;
mod file_moves_batch_and_cross_language;
mod file_moves_joined_reach;
mod file_moves_links_modules;
mod file_moves_packages_uses;
mod file_moves_reach_and_modules_edge;
mod file_moves_regressions_and_packages;
mod rename_accessors_conflicts;
mod rename_cross_language_and_physical;
mod rename_declaration_contract;
mod rename_edits_occurrences;
mod rename_file_moves;
mod rename_hiding_shadowing;
mod rename_identifiers_and_families;
mod rename_java_names;
mod rename_kotlin_spelling;
mod rename_member_identity;
mod rename_override_names;
mod rename_package_names;
mod rename_public;
mod rename_textual_occurrences_contract;
