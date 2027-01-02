// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call result and argument completion, postponed callback scheduling, receiver and function-value dispatch, and Java generic invocation attribution.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Errors do not constrain branch joins; nullability does. | pure data structure or algorithm | REQ-6961 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::branch_join_ignores_error_but_not_nullability_in_either_order` |
//! | Enclosing invocation arguments retain nested constraints; open variables are preserved. | pure data structure or algorithm | REQ-6961 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::standalone_join_keeps_open_variable_and_does_not_consume_enclosing_argument` |
//! | Only a matching informed generic branch loses its no-information fact. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::joined_type_clears_only_completed_generic_call_information` |
//! | Refreshing an Elvis result strips left nullability only. | pure data structure or algorithm | REQ-6961 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::elvis_refresh_removes_only_left_nullability` |
//! | Incomplete lambda results defer bounds to the enclosing joint system. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::nested_lambda_results_bind_only_after_incomplete_calls_are_removed` |
//! | Nested call completion uses its argument formal to solve a retained variable. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::nested_argument_completes_against_its_enclosing_formal` |
//! | Bare candidate selection checks type and arity. | pure data structure or algorithm | REQ-6102, REQ-6103 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::bare_candidate_checks_arity_and_argument_type` |
//! | Bare call shape lookup finds declared functions and rejects unknown names. | pure data structure or algorithm | REQ-2200 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::unqualified_call_shape_finds_declared_function_and_rejects_missing_name` |
//! | Only final function-value recovery accepts mismatched argument types. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::function_value_dispatch_requires_arguments_until_the_final_recovery_pass` |
//! | Function-value calls record an intrinsic signature for lowering. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::function_value_lowering_records_selected_signature_without_member_resolution` |
//! | Implicit-parameter candidates distinguish captured extension values and recovery. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::captured_implicit_parameter_recovery_depends_on_receiver_function_shape` |
//! | Local extension candidates require an extension-function type, and declared local calls retain their selected signature. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::local_extension_completion_requires_a_receiver_function_type` |
//! | Extension recovery requires a matching receiver and refuses wrong arguments until recovery. | pure data structure or algorithm | REQ-8498, REQ-6103 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::extension_recovery_distinguishes_wrong_arguments_from_wrong_receiver` |
//! | Selection through multiple receiver roots returns the matching root and type. | pure data structure or algorithm | REQ-2200 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::receiver_member_completion_selects_the_matching_root` |
//! | Function-value calls check declared smart-cast inputs, retain exact callback targets, and have no overload choice or disagreements. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::function_value_callee_checks_known_types_and_never_has_overload_disagreements` |
//! | Function-value signatures preserve ordinary-call receiver and name on arity fallback. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::callee_uses_value_signature_only_when_arity_matches` |
//! | Absent, partial, and unknown targets leave atoms unready; written inputs permit readiness, and forced recovery prioritizes literals that stand for variables. | pure data structure or algorithm | REQ-2350 | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::callback_atoms_resume_only_when_inputs_are_known` |
//! | Receiver and outer instance are both walked with no target before completion. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::receiver_and_outer_instance_schedule_as_standalone_before_call_completion` |
//! | Non-generic vararg targets preserve fixed parameters, repeat their element, and carry no input fixations or views. | pure data structure or algorithm | REQ-2331 | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::non_generic_targets_repeat_vararg_element_and_keep_fixed_formals` |
//! | An unresolved name rejects known arguments and has no unique candidate or argument disagreements. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::call_target_selection_has_no_unique_candidate_for_an_unresolved_name` |
//! | Java check phase records proper lowering targets and replaces provisional targets. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::java_formal_check_records_only_proper_targets_and_replaces_prior_target` |
//! | Java lambda attribution requires a lambda and functional target. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::java_lambda_attribution_refuses_non_lambda_and_non_functional_target` |
//! | Known plain argument types instantiate a generic callback input. | pure data structure or algorithm | REQ-2350 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::known_plain_argument_supplies_generic_callback_input` |
//! | Written Kotlin type arguments supply the invocation instantiation. | pure data structure or algorithm | REQ-6955 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::explicit_kotlin_type_argument_is_published_without_inference_from_actual` |
//! | The generic solver rejects a non-generic candidate. | an error path that no source file can reach | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::non_generic_candidate_is_not_completed_by_generic_solver` |
//! | Java poly invocations retain their context; ground results complete independently. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_generic_call_in_argument_position_keeps_its_context_unless_result_is_ground` |
//! | A standalone Java invocation publishes its inferred variables and result. | pure data structure or algorithm | REQ-2200 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_generic_standalone_call_publishes_the_inferred_arguments` |
//! | Lambda reattribution clears old state and diagnostics within its subtree only. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::finalizing_java_lambda_body_clears_only_the_replaced_subtree` |
//! | Kotlin lambda completion restores its surrounding frame and flow. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::kotlin_lambda_body_restores_frame_and_keeps_standalone_result` |
//! | A joint solution records only existing nested invocations with solved types. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::nested_solution_records_only_present_calls_with_solved_slots` |
//! | Ordinary arguments are scheduled before postponed callback continuations. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-2350 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::call_receiver_step_schedules_plain_arguments_before_postponed_callbacks` |
//! | Java lambda attribution rejects mismatched arities while retaining contextual descriptors for standalone recovery, accepts matching zero arity and retains unchanged input attribution. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_lambda_attribution_checks_sam_arity_then_records_successful_result` |
//! | Rejected suspension restores flow facts, diagnostics, expression types and return dependencies. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::rejected_suspension_rolls_back_trial_writes_and_implicit_return_dependencies` |
//! | Accepted suspension retains the nested context without publishing its speculative reports. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::accepted_suspension_keeps_joint_state_but_discards_trial_diagnostics` |
//! | Speculative rollback work scales with the call subtree. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::suspension_rollback_work_depends_on_call_subtree_instead_of_surrounding_body` |
//! | A call with all argument atoms complete dispatches immediately. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::kotlin_call_with_all_arguments_complete_dispatches_immediately` |
//! | Rejected nested and contract trials restore nested calls, flow and path-resolution facts. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::rejected_nested_and_contract_trials_restore_each_calls_state` |
//! | Unknown extension callees recover with an error type; known non-functions are refused. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::extension_function_value_recovers_unknown_callee_but_refuses_known_non_function` |
//! | A selected extension function value reports a wrong receiver and gives its result in recovery. | pure data structure or algorithm | REQ-8498 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::extension_function_value_reports_wrong_receiver_and_recovers_declared_result` |
//! | A rejected argument produces the application diagnostic only in recovery. | pure data structure or algorithm | REQ-6103 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::extension_function_value_reports_rejected_arguments_only_in_recovery` |
//! | The nullable receiver-function callee reports unsafe implicit invocation only in recovery. | pure data structure or algorithm | REQ-6156 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::nullable_extension_function_value_reports_unsafe_invoke_only_in_recovery` |
//! | Wrong function-value arity reports once and preserves the implicit parameter result. | pure data structure or algorithm | REQ-6102 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::function_value_arity_diagnostic_is_emitted_once_and_retains_recovery_result` |
//! | Nominal invocation records the selected operator while retaining the callee resolution. | pure data structure or algorithm | REQ-2200 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::nominal_function_value_records_invoke_operator_and_keeps_callee_resolution` |
//! | An inaccessible applicable invoke reports member visibility. | pure data structure or algorithm | REQ-5752 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::inaccessible_invoke_reports_member_access_instead_of_function_expected` |
//! | Declared bindings and implicit parameters participate in lexical order with candidate-specific applicability and identity. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::implicit_parameter_candidates_interleave_declared_bindings_and_lambda_parameters` |
//! | Captured parameters preserve lexical order and their read identity, omitting absent parameters. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::implicit_parameter_candidates_append_captured_sequence_and_skip_absent_read_parameter` |
//! | Infix receiver-function recovery reports the nullable receiver and preserves the result, while the non-null form reports unresolved infix invocation. | pure data structure or algorithm | REQ-6158 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::infix_receiver_function_value_reports_unsafe_receiver_and_retains_result` |
//! | A top-level extension invoke takes compatible arguments but is not a scoped invoke candidate. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::top_level_extension_invoke_is_applicable_but_not_scoped` |
//! | The local extension invoke wins over an applicable top-level extension and retains its declaration signature. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::local_extension_invoke_precedes_applicable_top_level_extension` |
//! | A member extension invoke uses the implicit dispatch receiver and retains member identity. | pure data structure or algorithm | REQ-2200 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::member_extension_invoke_on_implicit_dispatch_receiver_is_scoped` |
//! | Earlier plain arguments fix a Java deferred callback's input, whose output completes the invocation. | a port contract or isolated crate boundary using `vlie-test-mocks` | REQ-2350, REQ-2351 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_generic_call_infers_callback_output_after_plain_input` |
//! | A target contradicting argument constraints reports inference failure and leaves no result for downstream checks. | pure data structure or algorithm | REQ-2464 | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_generic_target_contradiction_reports_once_and_does_not_publish_recovery_type` |
//! | Declared-bound violations are reported separately and are suppressed once overload selection has reported the failure. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/completion.rs::java_generic_declared_bound_violation_remains_distinct_from_recovery` |
//! | A targetless callback is ready first; its standalone result supplies the next callback's target. | pure data structure or algorithm | REQ-2350 | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::targetless_callback_is_ready_and_its_value_informs_the_next_atom` |
//! | Unresolved callback recovery carries no input fixations or views and forces one unfinished atom at a time until completion. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::unresolved_callback_targets_force_only_the_first_remaining_atom` |
//! | An earlier nested call with a proper target resumes before a later ready callback and discards its speculative state. | pure data structure or algorithm | REQ-2350 | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::ready_nested_call_resumes_before_later_ready_callback_and_discards_trial_facts` |
//! | A resumed call or one with a proper enclosing target cannot start a second speculative trial. | pure data structure or algorithm | — | `tests/crates/vlie-inference-call-completion-tests/src/suspension.rs::resumed_call_and_proper_target_force_callback_without_another_trial` |
//! | A nullable written receiver is safe when the receiver-function formal accepts null; otherwise recovery reports K12004. | pure data structure or algorithm | REQ-6154 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::extension_function_value_nullable_receiver_is_safe_only_when_formal_accepts_null` |
//! | Bare implicit function parameters invoke successfully, report nullable invocation, recover undecided types and refuse known non-functions. | pure data structure or algorithm | REQ-6887, REQ-6156, REQ-5857 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::bare_implicit_function_parameter_invokes_and_recovers_according_to_type` |
//! | Receiver-function values accept a written receiver or a compatible implicit receiver and retain the JVM invoke signature. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::receiver_function_value_invoke_accepts_written_or_implicit_receiver` |
//! | A scoped invoke determines callback targets ahead of a same-named function, while a top-level extension invoke defers. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/targets.rs::scoped_invoke_callback_target_precedes_same_named_function_but_top_level_invoke_defers` |
//! | A function and value declared as `it` in one block precede its implicit parameter, with the function winning call selection. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::same_block_implicit_name_function_precedes_value_and_outer_parameter` |
//! | An enclosing lexical parameter supplies the candidate when no explicit captured sequence exists and is omitted when absent. | pure data structure or algorithm | REQ-6887 | `tests/crates/vlie-inference-call-completion-tests/src/dispatch.rs::implicit_parameter_candidate_at_enclosing_scope_uses_read_parameter_when_sequence_empty` |

/// Checks whether an unqualified call or classifier candidate takes the known arguments.
pub mod bare_call_applicability;
/// Completes unresolved branches against their common inferred type.
pub mod branch_join;
/// Completes invocation results, nested Kotlin constraints and generic member return types.
pub mod call_result_completion;
/// Checks extension invocation applicability and attributes the selected call.
pub mod extension_applicability;
/// Dispatches calls through function values, scoped extensions or invoke members.
pub mod function_value_dispatch;
/// Collects call candidates supplied by implicit lambda parameters.
pub mod implicit_parameter_candidates;
/// Attributes invocation and lambda bodies using candidate targets and expected arguments.
pub mod invocation_and_lambda_attribution;
/// Completes Java generic invocations against deferred argument and target constraints.
pub mod java_invocation_completion;
/// Resolves the callee and its expected argument targets.
mod kotlin_call_callee;
/// Schedules and completes postponed Kotlin callback arguments.
pub mod kotlin_call_postponed;
/// Completes a Kotlin call selected through an explicit receiver.
pub mod kotlin_receiver_completion;

/// Owner-level callee decisions available to the companion unit tests.
#[cfg(feature = "test-utils")]
pub mod test_utils {
    pub use crate::kotlin_call_callee::{CallSite, Callee, callee};
}
