// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate preparation and diagnostics, receiver and property lookup, and argument binding across Java and Kotlin.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Bare-call receiver selection prefers plain functions over extensions, orders implicit and literal receivers, and unwraps flexible function values. | pure data structure or algorithm | REQ-6102 | `tests/it/bare_call_receiver_selection/candidate_and_receiver.rs::candidate_builds_implicit_self_member_top_level_and_dispatched_extension` |
//! | Java call-application diagnosis reports arity, type-mismatch, varargs, ambiguity, diamond, callback-shape, and accessibility faults accurately. | pure data structure or algorithm | REQ-4650, REQ-4651, REQ-4652 | `tests/it/candidate_diagnostics/access_and_creations.rs::report_inaccessible_creation_returns_false_when_no_constructor_applies` |
//! | Candidate preparation builds diamond, Kotlin, and delegated constructors, enforces unchecked/extension/receiver constraints, and checks completed method refs. | pure data structure or algorithm | REQ-5498, REQ-5500 | `tests/it/candidate_preparation/diamond_constructors.rs::diamond_candidates_returns_none_for_non_generic_class` |
//! | Delegate extension probing substitutes receiver types without recording implicit-return reads until materialized and captures projected receivers. | pure data structure or algorithm | REQ-2200 | `tests/it/delegate_extension_probe.rs::extension_probe_and_result_match_exact_subtype_and_reject_unrelated_or_empty` |
//! | Extension candidate construction strips receiver parameters from Kotlin facade extensions while preserving top-level functions and dispatch receivers. | pure data structure or algorithm | REQ-2200 | `tests/it/extension_candidate.rs::declared_candidate_strips_receiver_from_kotlin_file_facade_extension_and_keeps_top_level_fn` |
//! | Extension property lookup orders declared properties, Java getters, and extensions across the lexical receiver tower and observes `@SinceKotlin` bounds. | pure data structure or algorithm | REQ-2200 | `tests/it/extension_property_lookup/implicit_before.rs::before_orders_declared_property_before_java_getter_before_extension_on_lambda_receiver` |
//! | Function-value candidates convert `TypeKind::Function` values to `invoke` signatures and unwrap Kotlin vararg array parameters. | pure data structure or algorithm | REQ-6102 | `tests/it/function_value_candidate.rs::function_value_unwraps_trailing_vararg_on_local_function_and_sets_varargs_true` |
//! | Java property lookup filters accessor shapes, pairs narrowed getters with supertype setters, and handles wildcard receivers and visibility. | pure data structure or algorithm | REQ-2200 | `tests/it/java_property_lookup/getters_and_accessors.rs::accessors_returns_empty_for_non_class_receivers` |
//! | Java property value reads record getter call resolutions, dispatch receivers, and property-call markers consistently. | pure data structure or algorithm | REQ-2200 | `tests/it/java_property_value.rs::call_value_records_getter_resolution_receiver_and_property_call_flag` |
//! | Kotlin call argument mapping aligns positional, named, default, spread, vararg, and inherited Java-override parameter metadata in check and attribution modes. | pure data structure or algorithm | REQ-6102 | `tests/it/kotlin_call_mapping/candidate_mapping_matrix.rs::map_candidate_arguments_without_call_expr_returns_unmapped_for_fixed_and_varargs` |
//! | Kotlin receiver member collection converts Kotlin/Java SAM parameters without truncation, resolves override hierarchies, and applies raw/mapped rules. | pure data structure or algorithm | REQ-6103 | `tests/it/kotlin_receiver_members/converted_parameters.rs::for_call_returns_none_when_no_parameter_converts` |
//! | Mapped member projection maps Kotlin standard types (`CharSequence`, `Throwable`, collections, `Map`) to their JVM receiver projections. | pure data structure or algorithm | REQ-2200 | `tests/it/mapped_member_projection.rs::java_receiver_projects_char_sequence_and_throwable_shown_members` |
//! | Member property receiver lookup resolves instance, companion, object, intersection, and `@SinceKotlin`-gated properties per use site. | pure data structure or algorithm | REQ-2200 | `tests/it/member_property_receiver.rs::member_property_for_use_resolves_kotlin_instance_companion_and_object_properties` |
//! | Place receiver queries detect `by`-delegated locals across nested bodies and locate enclosing dispatch receivers through inheritance. | pure data structure or algorithm | REQ-6403 | `tests/it/place_receivers.rs::delegated_local_distinguishes_delegated_and_plain_locals_in_same_body` |
//! | Value member lookup resolves fields, properties, enum entries, supertype visibility, wildcard projections, and init-block mutability. | pure data structure or algorithm | REQ-6401 | `tests/it/value_member_lookup/fields_and_projections.rs::lookup_field_in_type_respects_java_field_scopes_enums_and_owner_file_imports` |

/// Finds the receiver of an unqualified call candidate.
pub mod bare_call_receiver_selection;
/// Diagnoses rejected candidate arguments, bounds and receiver selection failures.
pub mod candidate_diagnostics;
/// Prepares constructor, member and extension candidates and their type constraints.
pub mod candidate_preparation;
/// Probes an extension property's delegated receiver and result type.
pub mod delegate_extension_probe;
/// Constructs a candidate from the extension declaration reached by lookup.
pub mod extension_candidate;
/// Resolves implicit and explicit extension property members.
pub mod extension_property_lookup;
/// Constructs a candidate signature for a callable function value.
pub mod function_value_candidate;
/// Finds Java accessor members exposed as Kotlin properties.
pub mod java_property_lookup;
/// Obtains the value type of a Java property candidate.
pub mod java_property_value;
/// Maps Kotlin call arguments to parameters and expected types.
pub mod kotlin_call_mapping;
/// Collects receiver member candidates and converts their parameter signatures.
pub mod kotlin_receiver_members;
/// The members a mapped Kotlin type has from its Java class (SPC-0530).
pub mod mapped_member_projection;
/// Finds the receiver that exposes a property member at the use site.
pub mod member_property_receiver;
/// Local-delegate identity and dispatch receiver queries for property reads.
pub mod place_receivers;
/// Finds value and field members through receiver types and applies their visibility rules.
pub mod value_member_lookup;
