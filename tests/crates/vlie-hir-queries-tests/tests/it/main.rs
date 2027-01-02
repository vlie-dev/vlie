// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public contract tests for HIR body queries, structural flow and inferred facts.

use vlie_test_support as _;

mod annotation_value_recovery;
mod body_invariants;
mod common;
mod contract_scope_shadowing;
mod declaration_pointer_queries;
mod deep_nesting_default_stack;
mod flow_recovery;
mod flow_skeleton_internals;
mod incremental;
mod inference_facts;
mod local_class_lookup;
mod lower_kotlin_tests;
mod lower_misc_tests;
mod query_api;
mod query_log;
mod source_locations;
mod synthetic_lowering;
