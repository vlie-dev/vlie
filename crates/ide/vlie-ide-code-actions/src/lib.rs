// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in code action registry, resolution, and diagnostic repair fixpoints.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Two accepted passes use one draft, and the workspace supplies warm before-state diagnostics. | incremental recomputation | REQ-8881, REQ-8882 | `tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs::fixpoint_defers_overlapping_edits_and_converges` |
//! | No eligible fix means no draft or recomputation of warm diagnostics. | incremental recomputation | REQ-8881 | `tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs::fixpoint_without_candidates_uses_the_warm_workspace_without_a_draft` |
//! | A batch keeps or adds the import that each of its edits needs. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_batch_imports.rs::a_batch_keeps_the_import_that_one_of_its_edits_needs` |
//! | Every registered code action provider has a harness fixture in each language it serves. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::every_registered_provider_has_its_fixtures` |
//! | A diagnostic’s range and the written ranges follow every edit of a file. | a pure data structure or algorithm | REQ-9806 | `tests/crates/vlie-ide-tests/tests/it/diagnostic_correspondence.rs::a_range_moves_with_the_edits_around_and_inside_it` |
//! | A diagnostic that only touches an edit does not stand at it. | a pure data structure or algorithm | REQ-9410 | `tests/crates/vlie-ide-tests/tests/it/diagnostic_correspondence.rs::a_neighbor_does_not_stand_at_the_edited_position` |
//! | A finding an edit moves to another site is new, though their count stays. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/diagnostic_correspondence.rs::exchanged_sites_are_new_across_edits_and_within_one` |
//! | Matching the findings of an edited file reads each edit a bounded number of times. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/diagnostic_correspondence.rs::matching_findings_reads_each_edit_a_bounded_number_of_times` |
//! | A `quickfix` code action that repairs one parse error and makes another fails the harness. | an error path that no source file can reach | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_exchanges_parse_errors_fails` |
//! | A `quickfix` code action that introduces a feature-gated error fails the harness. | an error path that no source file can reach | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_introduces_a_feature_gated_error_fails` |
//! | A `quickfix` code action that leaves its diagnostic fails the harness. | an error path that no source file can reach | REQ-9806 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_leaves_its_diagnostic_fails` |

pub mod code_actions;

use vlie_ide_edit::{add_override, formatting, imports, replace_text, transaction};
use vlie_ide_rename::rename;
use vlie_ide_symbol_queries::{callables, cursor_scope, navigation, semantic};
use vlie_ide_symbol_search::importable;
use vlie_ide_symbol_search::workspace_symbols;
