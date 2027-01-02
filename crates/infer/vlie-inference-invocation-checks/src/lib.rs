// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invocation applicability and argument diagnostics, constructor selection,
//! and receiver nullability checks.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Nullable receiver checks accept direct locals, grounded captured locals, and grounded implicit `it` while rejecting ungrounded or non-local receivers. | pure data structure or algorithm | REQ-6154 | `tests/it/assignment_and_nullability_checks.rs::receiver_is_local_accepts_grounded_captured_local_and_rejects_ungrounded` |
//! | Destructuring component checks on a nullable local emit `K12010` once per receiver and re-emit after speculative rollback. | pure data structure or algorithm | REQ-6160 | `tests/it/assignment_and_nullability_checks.rs::check_component_on_nullable_emits_once_per_receiver_and_skips_non_nullable_or_non_local` |
//! | For-loop iterator checks on a nullable local emit `K12009` with the receiver display type and skip non-null, error, or non-local receivers. | pure data structure or algorithm | REQ-6159 | `tests/it/assignment_and_nullability_checks.rs::check_iterator_on_nullable_emits_for_nullable_local_and_formats_display_type` |
//! | Bound callable reference checks emit `K12011` on nullable locals unless the selected extension accepts a nullable receiver. | pure data structure or algorithm | REQ-6161 | `tests/it/assignment_and_nullability_checks.rs::check_unsafe_callable_reference_honors_nullable_extension_flag_and_local_receiver` |
//! | Unsafe-call receiver recognition accepts grounded casts, branches, resolved properties, completed generic calls, and non-generic operator calls while rejecting error or unsolved receivers. | pure data structure or algorithm | REQ-6154 | `tests/it/assignment_and_nullability_checks.rs::known_unsafe_call_receiver_accepts_non_generic_operator_call_with_nullable_result` |
//! | Unsafe call and infix call reporting emit `K12004` and `K12008` while respecting safe-call inner suppression. | pure data structure or algorithm | REQ-6154, REQ-6158 | `tests/it/assignment_and_nullability_checks.rs::report_unsafe_call_emits_k12004_unless_safe_call_or_unknown_receiver` |
//! | Java assignment checks distinguish valid conversions, narrowing lossy conversions (`J08002`), incompatible types (`J08001`), and rigid type variables. | pure data structure or algorithm | REQ-3600 | `tests/it/assignment_and_nullability_checks.rs::check_java_assignment_distinguishes_valid_widening_constant_narrowing_and_mismatches` |
//! | Java lambda congruence checks enforce void/value block and expression body rules, isolate nested lambda returns, and remap `reported_at` for inference sites. | pure data structure or algorithm | REQ-6758 | `tests/it/functional_argument_checks/lambda_congruence.rs::value_block_lambda_checks_return_values_bare_returns_and_alive_end` |
//! | Method reference qualifiers, array constructor references, explicit type arguments, and member class arguments resolve cleanly across value, type-name, type-parameter, and supertype forms. | pure data structure or algorithm | REQ-2320 | `tests/it/functional_argument_checks/method_refs_and_signatures.rs::method_ref_qualifier_distinguishes_value_receiver_type_name_type_param_and_type_ref` |
//! | Kotlin local/anonymous function types, context parameters, written receivers, and SAM return unsolved checks preserve declared signatures and receiver order. | pure data structure or algorithm | REQ-2200 | `tests/it/functional_argument_checks/method_refs_and_signatures.rs::value_function_params_prepends_context_params_using_attributed_binding_or_written_fallback` |
//! | Varargs element accessibility unwraps single and multi-dimensional arrays and emits `J11014` for inaccessible element classes. | pure data structure or algorithm | REQ-2322 | `tests/it/invocation_checks/arguments_and_type_args.rs::check_varargs_element_accessible_reports_j11014_for_hidden_single_and_multidim_arrays` |
//! | Inferred candidate argument diagnosis checks only concrete fixed and varargs parameters and formats compact and verbose argument/lambda-arity mismatches accurately. | pure data structure or algorithm | REQ-2310 | `tests/it/invocation_checks/arguments_and_type_args.rs::diagnose_inferred_candidate_argument_handles_varargs_fixed_array_and_element_mismatch` |
//! | Raw-type erasure, member access checks, and Java maximally specific candidate tie-breaking honor JLS 4.8, 6.6, and 15.12.2.5. | pure data structure or algorithm | REQ-2334, REQ-2430 | `tests/it/invocation_checks/access_and_specificity.rs::tie_picks_identical_overriding_and_concrete_over_abstract_candidates` |
//! | Signature-polymorphic argument checking closes direct and conditional poly leaves against `java.lang.Object` without recording error types. | pure data structure or algorithm | REQ-5831 | `tests/it/java_polymorphic_argument_checks.rs::split_conditional_argument_retypes_each_poly_leaf_and_records_object_on_outer_conditional` |
//! | Operator diagnostic ranges highlight exact infix, `when-in`, assignment, compound-assignment, postfix, and range tokens while falling back to the full expression for prefix and index calls. | pure data structure or algorithm | REQ-6155 | `tests/it/operator_diagnostic_range.rs::binary_operators_highlight_exact_operator_tokens` |
//! | `SelectionLookup`, constructor visibility collection, API-unavailable detection, and SAM constructor applicability honor Java and Kotlin access and signature rules. | pure data structure or algorithm | REQ-2330 | `tests/it/receiver_and_constructor_selection/selection_and_constructors.rs::creation_constructors_handles_java_default_and_visibility_for_simple_vs_anonymous_creation` |
//! | Constructor delegation preserves identity type arguments for `this` calls, resource checking emits `J08015` for non-`AutoCloseable` Java resources, and poly retyping discards speculative diagnostics. | pure data structure or algorithm | REQ-5831 | `tests/it/receiver_and_constructor_selection/delegation_resources_and_poly.rs::retype_and_record_poly_argument_discards_speculative_diags_and_skips_recording_if_expr` |

/// Checks Java assignments and nullable receiver, callable reference and operator usage.
pub mod assignment_and_nullability_checks;
/// Checks Java functional argument congruence and resolves method-reference qualifiers.
pub mod functional_argument_checks;
/// Checks invocation arguments, explicit type arguments and candidate accessibility.
pub mod invocation_checks;
/// Checks polymorphic Java arguments against the selected invocation.
pub mod java_polymorphic_argument_checks;
/// Finds the operator token range to highlight in the body diagnostic.
pub mod operator_diagnostic_range;
/// Resolves constructors and selects invocation candidates through receiver types.
pub mod receiver_and_constructor_selection;
