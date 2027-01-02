// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for built-in code actions, registry, import resolution, and diagnostic fixpoints.

use vlie_test_support as _;

mod add_override_tests;
mod code_action_batch;
mod code_action_batch_edge_cases;
mod code_action_batch_imports;
mod code_action_diagnostic_batch;
mod code_action_fixpoint;
mod code_action_imports;
mod code_action_kotlin_import_sites;
mod code_action_layout;
mod code_action_options;
mod code_action_organize_and_compute;
mod code_action_registry_contracts;
mod code_action_registry_edge_cases;
mod diagnostic_code_actions_public;
mod imports_rewrite_tests;
