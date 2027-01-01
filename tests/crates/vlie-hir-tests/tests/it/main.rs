// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public HIR lowering, body query, source map, and HIR data model
//! tests.
//!
//! The HIR lowering integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `layer_hir` stays its own
//! binary, because it runs its own harness.

use vlie_test_support as _;

mod annotation_value_recovery;
mod body_invariants;
mod body_model_validation;
mod common;
mod contract_scope_shadowing;
mod declaration_pointer_queries;
mod deep_nesting_default_stack;
mod flow_skeleton_internals;
mod java_absent_operator;
mod java_empty_constructor;
mod java_field_init_context;
mod java_synthetic_lowering;
mod kotlin_absent_operator;
mod kotlin_class_initialization;
mod kotlin_synthetic_lowering;
mod literal_lowering_values;
mod lower_java_misc_tests;
mod lower_kotlin_tests;
mod lower_misc_tests;
mod narrow_target_identity;
mod query_api;
mod scope_index_algorithm;
mod scope_tree_algorithm;
mod synthetic_lowering;
