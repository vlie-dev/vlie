// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in code action registry, resolution, and diagnostic repair fixpoints.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Two accepted passes use one draft, and the workspace supplies warm before-state diagnostics. | incremental recomputation | REQ-8881, REQ-8882 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_fixpoint.rs::fixpoint_defers_overlapping_edits_and_converges` |
//! | No eligible fix means no draft or recomputation of warm diagnostics. | incremental recomputation | REQ-8881 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_fixpoint.rs::fixpoint_without_candidates_uses_the_warm_workspace_without_a_draft` |
//! | A batch keeps or adds the import that each of its edits needs. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_batch_imports.rs::a_batch_keeps_the_import_that_one_of_its_edits_needs` |
//! | Every registered code action provider has a harness fixture in each language it serves. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::every_registered_provider_has_its_fixtures` |
//! | Batch import preparation deduplicates conflicting simple names and drops edits overlapping the import block. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_batch_edge_cases.rs::batch_deduplicates_two_add_import_fixes_sharing_simple_name` |
//! | Diagnostic batch resolution deduplicates identical fixes and isolates overlapping or parse-broken sites. | a pure data structure or algorithm | REQ-9802 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_diagnostic_batch.rs::resolve_diagnostic_code_actions_isolates_edits_in_file_with_preexisting_parse_errors` |
//! | Organize imports adds unambiguous Java missing imports and honors on-demand thresholds. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_organize_and_compute.rs::organize_imports_adds_unambiguous_java_missing_imports_and_honors_thresholds` |
//! | Provider panics are isolated while Salsa cancellation propagates without being swallowed. | concurrency or cancellation | REQ-1460 | `tests/crates/vlie-ide-code-actions-tests/tests/it/code_action_registry_edge_cases.rs::registry_propagates_salsa_cancelled_without_swallowing` |
//! | A `quickfix` code action that repairs one parse error and makes another fails the harness. | an error path that no source file can reach | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_exchanges_parse_errors_fails` |
//! | A `quickfix` code action that introduces a feature-gated error fails the harness. | an error path that no source file can reach | REQ-9802 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_introduces_a_feature_gated_error_fails` |
//! | A `quickfix` code action that leaves its diagnostic fails the harness. | an error path that no source file can reach | REQ-9806 | `tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs::a_fix_that_leaves_its_diagnostic_fails` |

pub mod code_actions;

use vlie_ide_edit::{add_override, formatting, imports, replace_text, transaction};
use vlie_ide_rename::rename;
use vlie_ide_symbol_queries::{callables, cursor_scope, navigation, semantic};
use vlie_ide_symbol_search::importable;
use vlie_ide_symbol_search::workspace_symbols;
