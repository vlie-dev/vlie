// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Salsa database, input, identity, memoization, and
//! cancellation tests.

use vlie_test_support as _;

mod availability_levels;
mod call_cancellation;
mod core_types;
mod database;
mod database_queries;
mod declaring;
mod input_handle_guard;
mod inputs;
mod interned;
mod kotlinc_options;
mod lint_scope;
mod partial_eq_guard;
mod rebuild;
mod refinement;
mod rule_params;
mod rust_source;
mod salsa_value_guard;
mod test_db;
mod text_source;
mod vfs_bridge;
mod well_known;
mod diagnostic_policy_contract;
mod parse_observation_contract;
mod cancellation_scope_contract;
