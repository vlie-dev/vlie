// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Java and Kotlin body inference, constraints, flow,
//! attribution, and overload contract tests.

use vlie_test_support as _;

mod body_inference;
mod body_lowering_facts;
mod captured_write_scan;
mod castability;
mod companion_value_properties;
mod constraint_bounds;
mod constraint_substitution;
mod dataframe_refinement;
mod dataframe_schema;
mod declared_bounds;
mod delegate_type_methods;
mod flow_alias_recovery;
mod flow_aliases;
mod flow_fact_recovery;
mod inference_query_cycles;
mod inference_table;
mod inline_argument;
mod java_callback_captures;
mod java_captured_wildcard_calls;
mod java_constraints;
mod java_covariant_clone;
mod java_diamonds;
mod java_kotlin_constructors;
mod java_kotlin_overload;
mod java_nested_superclass;
mod java_type_views;
mod java_unresolved_arguments;
mod java_written_type_positions;
mod known_subtypes;
mod kotlin_argument_mapping;
mod kotlin_callable_refs;
mod kotlin_capture_approximation;
mod kotlin_capture_constraints;
mod kotlin_constraint_completion;
mod kotlin_constraint_direction;
mod kotlin_constraint_policy;
mod kotlin_constraint_reduction;
mod kotlin_constructors;
mod kotlin_direction_calculation;
mod kotlin_extensions;
mod kotlin_fixation_readiness;
mod kotlin_imports;
mod kotlin_integer_literal_constraints;
mod kotlin_multifile_overload;
mod kotlin_operators;
mod kotlin_policy_boundary;
mod kotlin_solved_bounds;
mod kotlin_solver_forks;
mod kotlin_unit_callback;
mod kotlin_upper_glb;
mod member_parameters;
mod override_delegation_uncertainty;
mod override_return;
mod platform_reading;
mod postponed_receiver_constraints;
mod refinements;
mod subtype_spellings;
mod supertype_chains;
mod type_display;
mod type_identity;
mod type_overrides;
mod type_relations;
