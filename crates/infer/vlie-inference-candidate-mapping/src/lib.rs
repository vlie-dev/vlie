// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Mapping callable, extension, constructor and property-invoke candidates to arguments and receivers in Java and Kotlin.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Assignment plugin receiver matching gates on configured annotations, read-only `val`/Java targets, and supertype hierarchy annotations. | pure data structure or algorithm | REQ-6602 | `tests/it/assignment_plugin_receiver_fit.rs::returns_false_when_kotlinc_options_are_absent_or_annotations_empty` |
//! | Bare candidate mapping collects callable function-value forms, implicit receivers, and unqualified call candidates across scopes. | pure data structure or algorithm | REQ-6102 | `tests/it/bare_candidate_mapping/mod.rs::function_value_forms_returns_empty_for_non_function_type` |
//! | Captured-type resolution captures projected receivers and array elements for calls, operators, and indexed accesses before approximation. | pure data structure or algorithm | REQ-2200 | `tests/it/captured_type/calls_and_operators.rs::index_on_projected_kotlin_array_and_java_reference_array_captures_element_unlike_primitive_array` |
//! | Extension member lookup collects declared and inherited extension functions and properties on class receivers with override deduplication. | pure data structure or algorithm | REQ-2200 | `tests/it/extension_member_lookup/lookup_and_properties.rs::extension_functions_of_returns_direct_member_extension_on_non_generic_owner` |
//! | Extension operator cache keys distinguish local bindings, top-level functions, and dispatched member extensions deterministically. | pure data structure or algorithm | REQ-6455 | `tests/it/extension_operator_cache_key.rs::local_binding_maps_to_local_key_and_ignores_dispatch` |
//! | Extension overload mapping evaluates receiver type-argument substitution and accepts only extensions fitting the actual receiver. | pure data structure or algorithm | REQ-6103 | `tests/it/extension_overload_mapping.rs::extensions_accepting_returns_all_false_for_unknown_file_id` |
//! | Extension property receiver fit requires non-null receivers for instance members while allowing nullable receivers on matching extensions. | pure data structure or algorithm | REQ-2200 | `tests/it/extension_property_receiver_fit.rs::takes_receiver_matches_instance_member_only_when_non_null` |
//! | Java argument mapping aligns fixed/vararg formals, splits conditional/switch leaves, tracks joined/pending callbacks, and checks unchecked invocations. | pure data structure or algorithm | REQ-4650 | `tests/it/java_argument_mapping/arguments_and_formals.rs::formal_at_fixed_arity_in_bounds_out_of_bounds_and_empty` |
//! | Kotlin call candidates compute effective parameters, specificity, generic equivalence, dispatch-receiver tie-breakers, and SAM priority ranks. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_call_candidate/construction_and_metadata.rs::new_without_call_expr_stays_unmapped_and_computes_positional_effective_params` |
//! | Kotlin call priority detects `@LowPriorityInOverloadResolution` and `@OverloadResolutionByLambdaReturnType` across source and bytecode declarations. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_call_priority.rs::has_low_priority_detects_top_level_and_member_and_extension_annotations` |
//! | Kotlin candidate members merge multi-root inherited members, apply explicit type arguments, and detect Java-method overrides. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_candidate_members.rs::members_of_classes_returns_empty_for_empty_and_non_applied_types` |
//! | Lambda candidate mapping projects Kotlin arguments, extracts explicit witnesses, and filters non-inherited Java interface statics. | pure data structure or algorithm | REQ-6102 | `tests/it/lambda_candidate_mapping.rs::map_kotlin_candidate_skips_mapping_in_java_and_projects_named_defaults_and_varargs_in_kotlin` |
//! | Mapped member applicability filters Java-mapped Kotlin receiver candidates against actual argument types. | pure data structure or algorithm | REQ-2200 | `tests/it/mapped_members.rs::empty_candidates_slice_returns_false` |
//! | Operator extension lookup recognizes direct, inherited, and Java operator methods and builds receiver-first operator extension candidates. | pure data structure or algorithm | REQ-6455 | `tests/it/operator_extension_lookup.rs::is_operator_recognizes_direct_kotlin_operator_and_rejects_plain_member` |
//! | Property assignment types resolve locals, explicit-field properties, nearer lambda-receiver properties, and Java bean properties without smart casts. | pure data structure or algorithm | REQ-6602 | `tests/it/property_assignment_types.rs::local_ref_returns_resolved_binding_type_and_fresh_var_for_error_var_or_missing` |
//! | Property invoke candidates order competing extension/member callable properties and handle unstable member-callee smart casts. | pure data structure or algorithm | REQ-6401 | `tests/it/property_invoke_candidates/competing_extensions.rs::competing_extension_property_returns_none_when_local_or_captured_competes` |
//! | Receiver call candidates collect class, local, anonymous, and inaccessible inherited methods and recover results from receiver misses. | pure data structure or algorithm | REQ-6102 | `tests/it/receiver_call_candidates/class_and_local_lookup.rs::receiver_call_candidates_collects_own_inaccessible_inherited_and_excludes_fields_and_hidden` |
//! | Setter access enforces `KValReassignment`, `KInvisibleSetter`, `@SinceKotlin` write gates, and `Write::Undecided` silence across Kotlin, scripts, and Java properties. | pure data structure or algorithm | REQ-6602 | `tests/it/setter_access/initializers_and_local.rs::check_allows_uninitialized_val_in_class_init_via_bare_and_this_only` |

/// Checks whether the assignment plugin applies to the actual property receiver.
pub mod assignment_plugin_receiver_fit;
/// Maps unqualified invocation candidates from functions, properties and receiver values.
pub mod bare_candidate_mapping;
/// Determines captured Kotlin expression types before approximation.
pub mod captured_type;
/// Identifies properties that expose a field declared explicitly in source.
pub(crate) mod explicit_property_fields;
/// Finds extension members and functions available through a receiver.
pub mod extension_member_lookup;
/// Computes the lookup key for cached extension operator candidates.
pub mod extension_operator_cache_key;
/// Maps extension overloads that accept the given receiver and its type arguments.
pub mod extension_overload_mapping;
/// Checks the actual receiver against an extension property's receiver type.
pub mod extension_property_receiver_fit;
/// Maps Java arguments to candidate parameters and completes unchecked nested invocations.
pub mod java_argument_mapping;
/// Represents a Kotlin call candidate and its typed constraints.
pub mod kotlin_call_candidate;
/// Orders Kotlin candidates by the receiver and declaration priority.
pub mod kotlin_call_priority;
/// Converts member candidates for Kotlin calls and checks override relationships.
pub mod kotlin_candidate_members;
/// Maps candidate parameter targets and argument positions for deferred lambda attribution.
pub mod lambda_candidate_mapping;
/// Checks applicability of candidates on Kotlin receivers whose members are mapped from Java.
pub mod mapped_members;
/// Collects extension functions implementing the required operator convention.
pub mod operator_extension_lookup;
/// Finds the type assigned through a field, setter or property.
pub mod property_assignment_types;
/// Collects callable property values competing at an invocation site.
pub mod property_invoke_candidates;
/// Collects call candidates through receiver and class members and explains lookup misses.
pub mod receiver_call_candidates;
/// Checks accessibility and writability of Kotlin property setters.
pub mod setter_access;
