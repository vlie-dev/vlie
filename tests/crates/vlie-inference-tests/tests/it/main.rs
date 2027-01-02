// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Java and Kotlin body inference, constraints, flow,
//! attribution, and overload contract tests.

use vlie_test_support as _;

mod body_inference;
mod body_lowering_facts;
mod castability;
mod companion_value_properties;
mod dataframe_refinement;
mod dataframe_schema;
mod declared_bounds;
mod delegate_type_methods;
mod inference_query_cycles;
mod inline_argument;
mod java_callback_captures;
mod java_captured_wildcard_calls;
mod java_covariant_clone;
mod java_diamonds;
mod java_kotlin_overload;
mod java_nested_superclass;
mod java_type_views;
mod java_unresolved_arguments;
mod known_subtypes;
mod kotlin_argument_mapping;
mod kotlin_callable_refs;
mod kotlin_constructors;
mod kotlin_extensions;
mod kotlin_imports;
mod kotlin_multifile_overload;
mod kotlin_operators;
mod kotlin_unit_callback;
mod member_parameters;
mod override_delegation_uncertainty;
mod override_return;
mod platform_reading;
mod refinements;
mod subtype_spellings;
mod type_display;
mod type_identity;
mod type_overrides;
mod type_relations;
