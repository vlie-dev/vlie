// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type alias, expanded type, JVM projection, and override visibility contract tests.

use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_name_resolution as _;
use vlie_test_support as _;

mod alias_classifier_lookup;
mod alias_declarations;
mod alias_enclosing_scopes;
mod alias_identity;
mod alias_support;
mod alias_visibility;
mod expansion_kotlin_type;
mod expansion_library_metadata;
mod expansion_limits;
mod expansion_metadata;
mod expansion_source_aliases;
mod expansion_structure;
mod expansion_substitution;
mod expansion_support;
mod expansion_type_references;
mod internal_names;
mod jvm_actuals;
mod jvm_classes;
mod jvm_companion_projection_work;
mod jvm_companions;
mod jvm_facades;
mod jvm_library;
mod jvm_members;
mod jvm_projection;
mod jvm_recomputation;
mod jvm_slots;
mod jvm_types;
mod jvm_value_class_wrappers;
mod jvm_value_classes;
mod jvm_view;
mod jvm_wildcards;
mod kotlin_expanded_type;
mod kotlin_metadata_alias_lowering;
mod kotlin_override_signature_visibility;
mod kotlin_type_aliases;
mod override_signatures;
mod override_visibility;
mod override_visibility_index;
mod type_aliases;
mod type_aliases_bounds;
mod type_aliases_coverage;
mod value_class_abi;
