// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overload applicability, receiver compatibility, functional
//! signatures, candidate constraint assembly, and selection.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Fixed, varargs, and Kotlin trailing-lambda argument pairing honors single-array vararg binding and strips bare Java type-parameter function arguments. | pure data structure or algorithm | REQ-2433 | `tests/it/call_constraints/argument_pairs_and_modes.rs::argument_pairs_varargs_single_matching_array_binds_whole_array` |
//! | Java constraint solving computes lubs, enforces declared and F-bounded bounds, handles explicit witnesses, and retries target contradictions cleanly. | pure data structure or algorithm | REQ-2416, REQ-2417 | `tests/it/call_constraints/java_solving_and_retry.rs::java_f_bounded_polymorphism_satisfied_violated_and_upper_only` |
//! | Java joint solving links nested calls, eager return resolution, wildcard capture bounds, callback exceptions, and explicitly or implicitly typed lambdas. | pure data structure or algorithm | REQ-5830, REQ-5872 | `tests/it/call_constraints/java_exceptions_and_callbacks.rs::java_callback_checked_exceptions_bound_open_throws_and_compute_lub` |
//! | Kotlin constraint solving honors full, partial, auto-partial, PCLA postponed, until-first-lambda, reified, `@OnlyInputTypes`, function lifting, and suspend conversion modes. | pure data structure or algorithm | REQ-2435, REQ-2443 | `tests/it/call_constraints/kotlin_solving_and_modes.rs::kotlin_call_mode_pcla_postponed_exports_bounds_and_keeps_uninferred_open` |
//! | Closing and denotability preserve kept captures, project non-kept captures cleanly, break cyclic captures, and memoize shared type DAGs. | pure data structure or algorithm | REQ-5830 | `tests/it/call_constraints/closing_and_denotability.rs::close_kept_capture_with_infer_var_closes_bounds_and_breaks_cycles` |
//! | Java method-reference sites compute accessible arities, raw-type second searches, JLS 15.13.1 compile-time declarations, and exact signatures including enclosing inner-class type arguments. | pure data structure or algorithm | REQ-2310, REQ-2311 | `tests/it/callable_reference_signatures/declaration_regressions.rs::unbound_zero_arg_instance_and_mismatched_static_instance_searches_return_missing` |
//! | Referenced generic methods instantiate explicit and inferred type arguments from SAM parameters and decide when an inexact generic reference joins enclosing inference. | pure data structure or algorithm | REQ-2311 | `tests/it/callable_reference_signatures/referenced_method_ops.rs::instantiate_generic_infers_multiple_params_with_nested_return` |
//! | `Candidate` construction covers Java/Kotlin source, local, facade, member-extension, extension-property, operator, and changed-signature declarations with receiver capture and raw erasure. | pure data structure or algorithm | REQ-5843 | `tests/it/candidate_constraints/candidate_of_and_sites.rs::of_java_receiver_site_captures_wildcards_in_params_and_projects_result` |
//! | Delegate receiver solving validates non-generic, nullable, flexible, generic, and bound-nullability receiver conformance against formal delegate receivers. | pure data structure or algorithm | REQ-2266 | `tests/it/delegate_receiver_solving.rs::sibling_type_param_bounds_evaluate_nullability_after_substitution` |
//! | Functional descriptors classify Java/Kotlin SAMs, merge override-equivalent descriptors and throws clauses per JLS 9.9, apply `sam-with-receiver`, and diagnose invalid Java lambdas, method refs, and intersections. | pure data structure or algorithm | REQ-2437 | `tests/it/functional_descriptors/descriptors_and_predicates.rs::merge_descriptors_intersects_throws_across_all_merged_methods` |
//! | Member type lookup resolves Java/Kotlin methods, fields, properties, Kotlin file facades, synthetic enum `entries`, and local/anonymous members in their declaring file scopes. | pure data structure or algorithm | REQ-2423 | `tests/it/member_type_lookup.rs::cross_file_member_types_resolve_against_declaring_file_imports` |
//! | Phased overload applicability, JLS 15.12.2.5 / 18.5.4 specificity, functional-shape matching, abstract tie merging, and undecided-overload checks select unique winners or preserve navigation candidates. | pure data structure or algorithm | REQ-2430, REQ-2438 | `tests/it/overload_selection/specificity_and_ties.rs::merge_abstracts_resolves_compatible_abstract_ties_and_rejects_mismatched_erasures_or_returns` |
//! | Extension receiver applicability validates exact, subtype, parameterized, nullable, type-parameter, intersection, and dispatched receivers for source and library extensions. | pure data structure or algorithm | REQ-2266 | `tests/it/receiver_applicability.rs::type_parameter_and_intersection_receivers_are_checked_via_upper_bounds` |
//! | Receiver reachability projects generic dispatch receivers through the Kotlin lexical implicit-receiver tower in innermost-first order and retains last sightings on refusal. | pure data structure or algorithm | REQ-2266 | `tests/it/receiver_reachability.rs::on_value_picks_innermost_implicit_receiver_whose_extension_accepts_value` |
//! | Source extension property resolution locates facade, class, and nested Kotlin properties, reports `K12004` on nullable dispatch receivers, and records postponed dispatch constraints. | pure data structure or algorithm | REQ-2266 | `tests/it/source_extension_property.rs::check_dispatch_records_postponed_constraints_for_non_generic_and_generic_properties` |

/// Call constraints.
pub mod call_constraints;
/// Builds callable reference signatures from source and binary member declarations.
pub mod callable_reference_signatures;
/// Candidate constraints.
pub mod candidate_constraints;
/// Delegate receiver solving.
pub mod delegate_receiver_solving;
/// Functional descriptors.
pub mod functional_descriptors;
/// Resolves member types through the receiver and its instantiated supertypes.
pub mod member_type_lookup;
/// Overload selection.
pub mod overload_selection;
/// Checks whether an invocation receiver satisfies a candidate's constraints.
pub mod receiver_applicability;
/// Receiver reachability.
pub mod receiver_reachability;
/// Source extension property.
pub mod source_extension_property;
