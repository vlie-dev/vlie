// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public HIR lowering, body query, source map, and HIR data model
//! tests.
//!
//! The HIR lowering integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `layer_hir` stays its own
//! binary, because it runs its own harness.

use vlie_test_support as _;

mod body_invariants;
mod common;
mod deep_nesting_default_stack;
mod lower_java_misc_tests;
mod lower_kotlin_tests;
mod lower_misc_tests;
mod query_api;
mod synthetic_lowering;
mod scope_index_algorithm;
mod scope_tree_algorithm;
mod narrow_target_identity;
mod body_model_validation;
mod literal_lowering_values;
mod java_synthetic_lowering;
mod java_absent_operator;
mod kotlin_synthetic_lowering;
mod kotlin_absent_operator;
mod kotlin_class_initialization;
mod java_empty_constructor;
mod java_field_init_context;
mod declaration_pointer_queries;
mod contract_scope_shadowing;
mod annotation_value_recovery;
mod flow_skeleton_internals;
