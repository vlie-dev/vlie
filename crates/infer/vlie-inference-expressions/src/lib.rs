// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression and statement attribution for operators, assignments,
//! calls, delegates, parameters, and literals.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | --- | --- | --- | --- |
//! | Compound assignment conventions pair arithmetic operators | public API | REQ-9420 | `src/operators.rs::assignment_names_pair_every_arithmetic_convention` |
//! | Compound assignments drop stale selections for unknown receiver | public API | REQ-9420 | `src/operators.rs::unknown_compound_assignment_removes_stale_operator_selection` |
//! | Assignment plugins preserve unknown receivers | public API | REQ-9420 | `src/processors.rs::assignment_plugin_does_not_invent_operator_on_unknown_receiver` |
//! | Callable applicability preserves candidate count on malformed input | public API | REQ-9420 | `src/calls.rs::callable_applicability_rejects_out_of_bounds_call_preserving_candidate_count` |
//! | Delegation suppresses follow-on errors for poisoned types | public API | REQ-9420 | `src/delegates_and_conventions.rs::unresolved_delegate_does_not_emit_secondary_contract_error` |
//! | Java indexing yields the array element and diagnoses scalars | public API | REQ-9420 | `src/operators.rs::java_index_returns_array_element_and_rejects_scalar` |
//! | Extension property selection handles empty and singleton sets | public API | REQ-9420 | `src/calls.rs::extension_property_priority_empty_and_singleton` |
//! | Classes outside lambdas have no implicit parameter capture | public API | REQ-9420 | `src/lambdas_and_statements.rs::implicit_parameter_recording_outside_lambda_has_no_capture` |
//! | Class-name invocation failure is silent for poisoned types | public API | REQ-9420 | `src/calls.rs::invocation_class_name_miss_on_unknown_type_is_silent` |
//! | Destructuring resolves each component and reports ambiguity or missing modifier | public API | REQ-9420 | `src/delegates_and_conventions.rs::destructuring_reports_ambiguous_component_and_missing_modifier_independently` |
//! | Java argument checking skips absent formals | public API | REQ-9420 | `src/calls.rs::java_argument_check_ignores_argument_without_formal` |
//! | Deferred attribution leaves non-lambdas intact | public API | REQ-9420 | `src/lambdas_and_statements.rs::deferred_lambda_attribution_ignores_non_lambda_expression` |
//! | Literal receiver lookup stops at an empty tower | public API | REQ-9420 | `src/calls.rs::literal_receiver_dispatch_empty_tower_does_not_resolve` |
//! | Named argument completion requires a call expression | public API | REQ-9420 | `src/calls.rs::named_arguments_non_call_has_no_parameters` |
//! | A non-Int compareTo result is diagnosed at the exact comparison token | public API | REQ-6453 | `src/operators.rs::compare_to_returns_int_or_reports_the_operator` |
//! | Unknown receivers prevent operator overload selection | public API | REQ-9420 | `src/operators.rs::operator_selection_unknown_receiver_does_not_guess_overload` |
//! | Operator reporting distinguishes unknown from ambiguous selections | public API | REQ-9420 | `src/operators.rs::operator_report_distinguishes_unknown_ambiguous_and_empty_range` |
//! | Parameter defaults preserve the outer expected frame | public API | REQ-9420 | `src/lambdas_and_statements.rs::parameter_default_checks_declared_type_and_restores_expected_frame` |
//! | Unconfigured processors contribute no local or throws facts | public API | REQ-9420 | `src/processors.rs::processor_facts_unconfigured_annotations_do_not_change_inference` |
//! | The this-value call requires the this name | public API | REQ-9420 | `src/calls.rs::property_call_dispatch_this_requires_this_name` |
//! | Property value checks diagnose incompatible types | public API | REQ-9420 | `src/calls.rs::property_value_check_accepts_same_type_and_reports_mismatch` |
//! | Java conditional narrowing observes constant range boundaries | public API | REQ-9420 | `src/lambdas_and_statements.rs::java_conditional_constant_narrowing_respects_signed_byte_limit` |
//! | Local declaration schedules its initializer against its type | public API | REQ-9420 | `src/lambdas_and_statements.rs::declaration_statement_schedules_initializer_before_post_and_carries_declared_type` |
//! | Assignment plugin accepts plain assign and requires Unit | public API | REQ-9420 | `src/processors.rs::assignment_plugin_accepts_plain_assign_method_but_requires_unit_result` |
//! | Assignment plugin reports an inapplicable member | public API | REQ-9420 | `src/processors.rs::assignment_plugin_inapplicable_single_member_reports_candidate` |
//! | Generic extension receiver constrains argument types | public API | REQ-9420 | `src/calls.rs::generic_extension_receiver_restricts_argument_to_receiver_type` |
//! | Named argument completion filters occupied and incompatible inputs | public API | REQ-9420 | `src/calls.rs::named_arguments_skip_used_parameters_and_reject_incompatible_written_value` |
//! | Processor local types match resolved declarations | public API | REQ-9420 | `src/processors.rs::processor_local_types_use_resolved_identity_and_plugin_activation` |
//! | Processor throws exemptions match member slots and types | public API | REQ-9420 | `src/processors.rs::processor_sneaky_throws_respects_method_slot_and_resolved_class` |
//! | Mutable delegates require a setter | public API | REQ-9420 | `src/delegates_and_conventions.rs::delegate_contract_reports_missing_setter_only_for_mutable_property` |
//! | Member properties invoke their function value | public API | REQ-9420 | `src/calls.rs::member_property_call_reaches_function_value_only_when_invokable` |
//! | The deferred property pass rejects an ordinary invokable implicit member without a call resolution or diagnostics. | public API | REQ-9420 | `src/calls.rs::deferred_member_property_call_rejects_an_ordinary_callable_property` |
//! | Processor extension methods respect pass and visibility | public API | REQ-9420 | `src/processors.rs::processor_extension_method_matches_pass_and_static_visibility` |
//! | Specific extension receiver wins regardless of candidate order | public API | REQ-9420 | `src/calls.rs::extension_property_priority_picks_specific_receiver_independent_of_order` |
//! | Ambiguous extension properties preserve candidate order | public API | REQ-9420 | `src/calls.rs::extension_property_priority_ambiguous_intersection_keeps_first_candidate` |
//! | Lambda-local classes capture the typed or unsolved implicit parameter | public API | REQ-9420 | `src/lambdas_and_statements.rs::implicit_parameter_recording_captures_typed_parameter_and_dotted_call_candidate` |
//! | The loop convention checks all three functions and Boolean hasNext | public API | REQ-9420 | `src/delegates_and_conventions.rs::for_loop_conventions_resolve_iterator_steps_and_require_boolean_has_next` |
//! | Ambiguous iterator stops lookup of its subsequent conventions | public API | REQ-9420 | `src/delegates_and_conventions.rs::ambiguous_iterator_does_not_invent_step_diagnostics` |
//! | Stale delegate constraints on both the annotation and call are removed | public API | REQ-9420 | `src/delegates_and_conventions.rs::annotated_delegate_preparation_clears_wrapper_and_factory_constraints` |
//! | A provider redirects delegate accessor selection | public API | REQ-9420 | `src/delegates_and_conventions.rs::delegate_provider_redirects_getter_and_setter_to_provided_type` |
//! | Literal receiver selection passes inapplicable members | public API | REQ-9420 | `src/calls.rs::literal_receiver_dispatch_passes_inapplicable_inner_member_for_outer_applicable_member` |
//! | Ordinary receiver members beat low-priority members | public API | REQ-9420 | `src/calls.rs::literal_receiver_dispatch_selects_ordinary_receiver_before_low_priority_member` |
//! | Deferred lambda scheduling binds solved inputs and preserves context | public API | REQ-9420 | `src/lambdas_and_statements.rs::deferred_lambda_binds_solved_input_and_preserves_outer_targets` |
//! | A deferred lambda with a wrong-arity target leaves its prior state | public API | REQ-9420 | `src/lambdas_and_statements.rs::deferred_lambda_wrong_arity_preserves_binding_and_recorded_type` |
//! | Rejected lambda trial restores the previous implicit receiver | public API | REQ-9420 | `src/lambdas_and_statements.rs::speculative_lambda_receiver_is_restored_on_rejection` |
//! | Written vararg elements and named arrays preserve nameable tail | public API | REQ-9420 | `src/calls.rs::named_arguments_positional_and_named_vararg_leave_tail_nameable` |
//! | Mixed named and positional arguments preserve their slots | public API | REQ-9420 | `src/calls.rs::named_arguments_mixed_names_preserve_positions_and_written_types` |
//! | Contains callback receives expected type from the right operand | public API | REQ-9716 | `src/operators.rs::contains_callback_schedules_left_operand_against_right_receiver` |
//! | Nullable numeric receivers use operator extensions | public API | REQ-9420 | `src/operators.rs::nullable_int_plus_uses_extension_instead_of_builtin` |
//! | Nullable collections allow assignment through applicable extensions | public API | REQ-9420 | `src/operators.rs::nullable_collection_compound_assignment_considers_value_and_assignment_extensions` |
//! | Incomplete compound assignments keep their operator range inside the expression | public API | REQ-9420 | `src/operators.rs::compound_assignment_range_at_eof_is_bounded_by_expression` |
//! | Smart-cast property writes check against declared property type | public API | REQ-9420 | `src/operators.rs::smart_cast_property_assignment_checks_result_against_written_type` |
//!
//! The table records individual public decisions. Specialized receiver,
//! overload, constructor and delegate states remain to be inventoried
//! against the per-module unit coverage report (see #4281).

/// Selects the operator implementing a Kotlin compound assignment.
pub mod assign_operator;
/// Attributes the configured Kotlin assignment plugin's operator call.
pub mod assignment_plugin_attribution;
/// Checks applicability of callable member candidates to the given invocation.
pub mod callable_applicability;
/// Checks delegate-receiver constraints and conventional property operator contracts.
pub mod delegate_contract_attribution;
/// Attributes class, field, index and member-access expressions.
pub mod expression_lookup;
/// Selects the most specific applicable extension property.
pub mod extension_property_priority;
/// Records the inferred implicit parameter class at a lambda receiver.
pub mod implicit_parameter_class_recording;
/// Attributes invocations and reports rejected arguments and constructors.
pub mod invocation_attribution;
/// Resolves iterator and destructuring component operators and detects ambiguity.
pub mod iteration_and_component_conventions;
/// Attributes Java member invocations through their selected receiver.
pub mod java_member_attribution;
/// Schedules deferred lambda attribution and completes constructor signatures.
pub mod lambda_and_constructor_scheduling;
/// Selects the receiver type for operator calls on integer literals.
pub mod literal_receiver_dispatch;
/// Determines the available parameter names for a Kotlin named argument.
pub mod named_arguments;
/// Attributes conventional operators, indexed writes and comparison results.
pub mod operator_attribution;
/// Collects operator candidates and selects the applicable overload.
pub mod operator_overload_selection;
/// Reports Kotlin operator lookup failures.
pub mod operator_report;
/// Attributes a parameter default against its declared type.
pub mod parameter_default_attribution;
/// Applies annotation processor plugin facts during Java inference.
pub mod processor_facts;
/// Dispatches Java and Kotlin property values through their callable members.
pub mod property_call_dispatch;
/// Checks that an attributed value is compatible with the declaring property type.
pub mod property_value_checks;
/// Checks statements, declared locals and unsafe calls during the body walk.
pub mod statement_attribution;
