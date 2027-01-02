// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-walk diagnostic passes: checked exceptions, lints, deprecation,
//! switch labels, DSL scopes, final fields, and guards.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Checked calls report when they escape their declared or caught exception bounds | isolated crate boundary | REQ-2850 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::unhandled_checked_call_reports_but_runtime_exception_does_not` |
//! | Declared supertypes and catch handlers cover checked calls | isolated crate boundary | REQ-7560 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::declared_supertype_and_matching_catch_cover_checked_call` |
//! | Never-thrown catch reports require known callees | isolated crate boundary | REQ-5105 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::never_thrown_exception_requires_known_call_resolution` |
//! | Argument exception collection preserves unknown callees and deduplicates known throws | isolated crate boundary | REQ-2851 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::argument_exception_collection_deduplicates_and_requires_known_callees` |
//! | Callback throws are collected from typed lambda bodies | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::callback_lambda_requires_typed_body_and_collects_only_checked_throws` |
//! | Method reference throws follow the selected declaration | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::callback_method_reference_uses_selected_declaration` |
//! | A deprecated member report requires the warning and a selected deprecated declaration | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::deprecated_use_requires_selected_deprecated_member_and_enabled_warning` |
//! | Final field assignment distinguishes writable members and initializing constructors | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::final_field_assignment_reports_only_final_member_in_method` |
//! | A constructor may initialize its own blank final field | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::blank_final_field_can_be_initialized_by_own_constructor` |
//! | Identity checking distinguishes fixed arity from variable arity | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::identity_warning_checks_annotated_arguments_and_varargs_only` |
//! | Non-public platform access from a serializable target receives the serial warning | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::serializable_reference_warns_only_for_nonpublic_platform_member` |
//! | Only a value-position type name receives a wrong-kind report | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::bare_type_is_rejected_but_static_receiver_is_a_type_name` |
//! | A type name in a case constant requires a pattern | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::type_name_in_case_is_reported_as_expected_pattern` |
//! | A guard reports only simple assignments to an outer variable | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::guard_only_reports_simple_assignment_to_outer_local` |
//! | Unknown guard assignment targets do not cascade | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::unresolved_guard_target_is_silent` |
//! | Repeated switch constants are reported at each repetition | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::switch_duplicate_constant_reports_once` |
//! | Redundant casts require equal and non-error types | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::redundant_cast_requires_equal_known_operand_and_target_types` |
//! | Block value extraction prefers the tail, then the last expression | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::block_value_prefers_tail_to_last_statement` |
//! | Only omitted expression-body return types produce implicit return reads | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::omitted_return_call_records_only_expression_body_with_no_explicit_type` |
//! | Java call resolutions do not enter the Kotlin implicit return graph | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::java_call_does_not_record_an_implicit_return_read` |
//! | A nearer DSL receiver hides an outer receiver only for shared markers | isolated crate boundary | REQ-2525 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::nearer_dsl_receiver_hides_outer_dispatch_only_when_markers_match` |
//! | Raw calls warn only for parameters differing from erasure (including annotated arrays of type variables) and raw receivers | isolated crate boundary | REQ-4571 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::raw_call_reports_erased_parameters_but_not_ordinary_or_typed_receivers` |
//! | Static access warnings distinguish values from type receivers | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::static_access_warns_on_value_but_not_type_receiver` |
//! | Compound assignment narrowing respects constants and widening | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::lossy_compound_assignment_respects_constant_narrowing_and_widening` |
//! | A pattern variable declared within a guard is writable there | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::guard_allows_assignment_to_pattern_variable_declared_inside_it` |
//! | Repeated enum labels resolve against the selector type | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::duplicate_enum_label_uses_selector_for_unqualified_constant` |
//! | False guards report without making a pattern unconditional | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::switch_false_guard_is_reported_without_marking_pattern_unconditional` |
//! | A default and unconditional pattern conflict in either order | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::switch_unconditional_pattern_conflicts_with_default_in_either_order` |
//! | Try-resource variables remain implicitly final | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::try_resource_assignment_is_reported_but_local_assignment_is_not` |
//! | Ordinary deprecation suppression does not suppress removal warnings | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::ordinary_deprecation_is_suppressed_inside_deprecated_method_but_removal_is_not` |
//! | Serializable owners are exempt from serializable access warnings | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::serializable_reference_exempts_nonplatform_package_and_serializable_owner` |
//! | Raw parameter inspection reaches the innermost type of deep arrays | isolated crate boundary | REQ-4571 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::raw_call_reports_erased_parameters_beyond_sixty_four_array_dimensions` |
//! | Switch duplicates distinguish signed zero and canonicalize NaNs | isolated crate boundary | REQ-6831 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::floating_duplicate_keys_distinguish_signed_zero_and_canonicalize_nan` |
//! | Repeated null and folded string values are duplicate labels | isolated crate boundary | REQ-6831 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::null_and_string_duplicate_keys_do_not_confuse_distinct_strings` |
//! | Integral case keys compare by numeric value across widths | isolated crate boundary | REQ-6831 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::numeric_duplicate_keys_merge_integral_widths` |
//! | Boolean duplicates and exhaustive values report separately | isolated crate boundary | REQ-6831 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::boolean_labels_report_duplication_and_collective_exhaustiveness` |
//! | An unguarded supertype pattern dominates a later subtype pattern | isolated crate boundary | REQ-5052 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::earlier_pattern_dominates_subtype_only_when_unguarded` |
//! | The second unconditional pattern reports once | isolated crate boundary | REQ-5382 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::two_unconditional_patterns_report_second_only` |
//! | Unchecked assignment and cast require an unchecked source conversion | isolated crate boundary | REQ-4561, REQ-4569 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::unchecked_assignment_and_cast_use_resolved_source_and_target_types` |
//! | Conditional assignment reports unchecked leaf conversions independently | isolated crate boundary | REQ-4569 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::unchecked_assignment_walk_reaches_conditional_leaves_individually` |
//! | Unchecked field assignment requires a raw instance and a variable type | isolated crate boundary | REQ-5485 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::unchecked_field_assignment_requires_raw_instance_and_variable_type` |
//! | Generic array creation requires a nonreifiable variable-arity element without a trusted annotation | isolated crate boundary | REQ-4565 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::generic_array_creation_distinguishes_nonreifiable_fixed_and_trusted_invocation` |
//! | Unchecked invocation reports its applicability and each unchecked argument | isolated crate boundary | REQ-4566 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::unchecked_invocation_and_argument_reports_follow_actual_conversion` |
//! | Raw superclass constructor calls inspect the innermost array type | isolated crate boundary | REQ-5792 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::raw_super_constructor_checks_deep_array_parameter_erasure` |
//! | Raw and anonymous constructor creations inspect deep erased parameters | isolated crate boundary | REQ-5792 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::raw_new_and_anonymous_constructor_checks_deep_arrays` |
//! | Override-equivalent abstract throws intersect across the receiver bounds | isolated crate boundary | REQ-5764 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::intersection_receiver_abstract_throws_intersect_known_declarations` |
//! | An unknown throws clause on another bound prevents a definite catch verdict | isolated crate boundary | REQ-5764 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::intersection_receiver_with_unknown_abstract_throws_leaves_catch_unknown` |
//! | A finally block throws outside its try handlers | isolated crate boundary | REQ-5109 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::nested_handlers_cover_inner_call_and_rethrow_but_not_finally_outside_handler` |
//! | Deeply nested matching catches and rethrows preserve the thrown type | isolated crate boundary | REQ-7560 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::deeply_nested_rethrows_preserve_checked_type_at_direct_pass_boundary` |
//! | A deprecated local class suppresses ordinary deprecation within its body | isolated crate boundary | REQ-9900 | `tests/crates/vlie-inference-diagnostics-tests/src/members.rs::local_class_deprecation_suppresses_only_its_own_method_body` |
//! | An unguarded pattern dominates a compatible constant, while a guarded pattern does not | isolated crate boundary | REQ-5052 | `tests/crates/vlie-inference-diagnostics-tests/src/switch_cases.rs::unguarded_string_pattern_dominates_constant_but_guarded_pattern_does_not` |
//! | Argument bodies with no Throwable anchor distinguish calls from call-free expressions | isolated crate boundary | REQ-2851 | `tests/crates/vlie-inference-diagnostics-tests/src/checked.rs::argument_without_throwable_is_known_only_when_it_does_not_call` |
//! | A block ending in a declaration has no value | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::block_ending_in_declaration_has_no_value` |
//! | Kotlin type names do not trigger Java wrong-kind diagnostics | isolated crate boundary | REQ-9420 | `tests/crates/vlie-inference-diagnostics-tests/src/kotlin.rs::kotlin_type_name_is_not_java_wrong_kind_diagnostic` |
//! | Anonymous diamond constructors read the inferred superclass and suppress unknown supertypes | isolated crate boundary | REQ-5792 | `tests/crates/vlie-inference-diagnostics-tests/src/lint_cases.rs::anonymous_diamond_constructor_reads_inferred_supertype_rawness` |
//! | Guard field assignment requires a resolved field inside the guard | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::guard_reports_resolved_this_field_but_ignores_unknown_and_outside_fields` |
//! | A captured variable cannot be assigned from a switch guard | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::guard_captured_variable_assignment_is_reported_in_local_class_body` |
//! | Nested guards choose the innermost scope and restore the enclosing scope after it | isolated crate boundary | REQ-5394 | `tests/crates/vlie-inference-diagnostics-tests/src/expressions.rs::nested_guard_uses_innermost_guard_and_restores_enclosing_guard_scope` |
//!
//! Auxiliary inputs, binary and configured deprecation, special lint
//! combinations, checked constructor and resource paths, and local
//! serializable captures require further distinct typed witnesses
//! (see #4281 and archive fixture migration #4279).

/// Checked-exception flow analysis (`J23001` / `J23003`).
pub mod checked;
/// Deprecated member and type usage diagnostics (`J30001` / `J30002`).
pub mod deprecation;
/// Kotlin `@DslMarker` scope restriction checks (`K06004`).
pub mod dsl_scope;
/// Java `final` field assignment checks (`J21006`).
pub mod final_fields;
/// Java switch guard assignment checks (`J21008`).
pub mod guard_assign;
/// Value-based class identity checks (`J32006`).
pub mod identity;
/// Recording of expressions that read omitted Kotlin return types.
pub mod implicit_calls;
/// Type-name-as-value misuse checks (`J08006`).
pub mod kind_check;
/// Off-by-default inference lint warnings (`J07007`, `J08012`, `J29002`).
pub mod lint;
/// Serializable lambda and class access checks (`J31015`, `J31016`).
pub mod serial_access;
/// Java switch label validation (`J22004`, `J22006`..`J22008`).
pub mod switch_labels;

pub use checked::{argument_exceptions, check_exceptions};
pub use deprecation::check_deprecated_uses;
pub use dsl_scope::check_dsl_scopes;
pub use final_fields::check_final_field_assignments;
pub use guard_assign::check_guard_assignments;
pub use identity::check_requires_identity;
pub use implicit_calls::{block_value, record_implicit_return_calls};
pub use kind_check::{check_unexpected_type, is_type_as_value};
pub use lint::{check_lints, is_unchecked_conversion};
pub use serial_access::check_serializable_access;
pub use switch_labels::check_switch_labels;
