// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked body inference, inference diagnostics, and cyclic body
//! queries.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A Kotlin `super` delegation maps spread arrays and literal targets to its selected constructor, rejecting an incompatible spread. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/delegation_and_builder.rs::kotlin_super_delegation_maps_spread_and_contextual_integer_argument` |
//! | A Kotlin `this` delegation maps spread arrays and literal targets to its selected constructor, rejecting an incompatible spread. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/delegation_and_builder.rs::kotlin_this_delegation_maps_spread_and_contextual_integer_argument` |
//! | Builder inference fixes variables in a source receiver type alias from body calls and rejects unconstrained builders. | public API | REQ-8466 | `tests/crates/vlie-inference-bodies-tests/src/delegation_and_builder.rs::builder_inference_solves_receiver_variables_through_source_typealias` |
//! | Builder inference fixes postponed variables carried by Java generic flexible array result types. | public API | REQ-8466 | `tests/crates/vlie-inference-bodies-tests/src/delegation_and_builder.rs::builder_inference_solves_variables_in_flexible_java_array_types` |
//! | Named-parameter completion leaves the trailing parameter available after positional and named vararg elements, and rejects a wrong argument type. | public API | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/review_facades.rs::kotlin_nameable_parameters_source_vararg_named_and_positional` |
//! | Mixed positional and named arguments leave only the correctly mapped nameable slots. | public API | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/review_facades.rs::kotlin_nameable_parameters_mixed_named_and_positional` |
//! | A bound discovered later for a nested generic call is charged to its enclosing call. | public API | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/review_facades.rs::bounded_late_t_charges_enclosing_call` |
//! | The expression-walk port returns and records the same literal type in the real and scripted implementations. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_returns_and_records_the_expression_type` |
//! | The expression-walk port records types of children in a walked body. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_records_child_body_expression_types` |
//! | Both walk implementations complete a call and ignore a noncall. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_completes_calls_and_ignores_non_calls` |
//! | The walk port refuses to retype a standalone non-poly argument. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_refuses_to_retype_a_non_poly_argument` |
//! | An unknown receiver gives no operator or callback candidate. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_unknown_receiver_has_no_operator_or_callback_candidate` |
//! | Empty extension-property candidates give no selected property. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_empty_extension_candidates_select_nothing` |
//! | A class outside an implicit-parameter lambda has no recorded implicit parameter. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_outside_lambda_class_records_no_implicit_parameter` |
//! | A literal condition carries no local narrowing fact. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_literal_condition_has_no_local_narrowings` |
//! | An unresolved Kotlin callable reference has error type. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_port_unresolved_reference_has_error_type` |
//! | A nested mock walk script restores the outer response even when it unwinds. | port contract | REQ-9420 | `tests/crates/vlie-inference-bodies-tests/src/walk_contract.rs::walk_script_restores_outer_response_after_nested_scope` |
//! | A moved Java call selects the applicable more-specific rival and ignores rivals outside its receiver hierarchy. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::moved_java_calls_compete_with_applicable_rivals_and_ignore_unreachable_owners` |
//! | A Kotlin call continues to a farther import only when the nearer method is inapplicable. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::moved_kotlin_call_falls_back_only_when_nearer_import_is_inapplicable` |
//! | A Java call stops at a nearer named import even when its method is inapplicable. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::moved_java_call_stops_at_nearer_import_even_when_inapplicable` |
//! | Moved local and anonymous members map to their declaring bodies and read captured locals. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::local_and_anonymous_method_bodies_recover_their_lexical_owner` |
//! | An absent source file or declaration path yields no changed body or member body. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::stale_source_member_or_missing_file_has_no_body` |
//! | Solved generic-call type arguments belong only to the selected method owner. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::solved_method_arguments_require_the_selected_parameter_owner` |
//! | Implicit Kotlin property and member return types remain available to Kotlin and JVM readers, except cycles. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::implicit_property_and_member_returns_project_to_the_reading_language` |
//! | A read of an omitted result type reports the reached recursion cycle. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::implicit_read_reports_only_a_cycle_reached_by_the_read` |
//! | The Java and Kotlin source type-node projections distinguish primitive, reference and error positions. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::source_type_nodes_convert_primitive_and_boxed_positions` |
//! | Schema navigation refuses a nonschema member, an out-of-range column and a stale call address. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::schema_navigation_refuses_plain_members_and_obsolete_column_addresses` |
//! | Inference-backed name resolution distinguishes enhanced and classic switch selectors. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::inference_resolution_facts_read_switch_selector_types` |
//! | The memo flush evicts an unused acyclic file-diagnostic result on revision advance. | public API | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::body_memo_flush_evicts_acyclic_file_diagnostics_on_the_next_revision` |
//! | A compound assignment using `plus` reports a result type that cannot be assigned back. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/assign_operator.rs::value_only_compound_assign_with_incompatible_plus_return_emits_type_mismatch` |
//! | Nested catches and rethrows with matching throws clauses remain diagnostic-free. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/checked.rs::deeply_nested_try_blocks_stay_linear` |
//! | Deprecated local classes suppress deprecation warnings only in their own bodies. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/deprecation.rs::deprecated_local_class_suppresses_deprecation_warning` |
//! | A DSL marker hides outer receiver extension operators and properties. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/dsl_scope.rs::dsl_marker_hides_outer_member_extension_operator_and_property` |
//! | Identity warnings apply to the variadic argument, with no warning on an extra fixed-arity argument. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/identity.rs::non_varargs_extra_argument_does_not_report_identity_warning` |
//! | An erroneous value-based type does not leak an error placeholder into an identity diagnostic. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/identity.rs::error_typed_value_based_does_not_leak_error_in_diagnostic` |
//! | Redundant-cast lint stays silent when type arguments are unresolved. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/lint.rs::cast_with_unknown_type_argument_does_not_emit_redundant_cast` |
//! | An annotated type-variable parameter does not suppress unchecked raw-call lint. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/lint.rs::raw_call_with_annotated_type_variable_parameter_emits_unchecked_call` |
//! | An unchecked assignment in a deep ternary chain is reported within the inference stack bound. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/lint.rs::deeply_nested_ternary_chain_does_not_overflow_stack` |
//! | Serializable method references report nonpublic access where the lint applies. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/serial_access.rs::serializable_method_reference_reports_non_public_member_access` |
//! | Serializable member-access checks handle anonymous and local owners. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/serial_access.rs::anonymous_and_local_owner_members_do_not_panic` |
//! | The Boolean exhaustiveness diagnostic does not apply to a switch over Object. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/switch_labels.rs::object_switch_with_boolean_cases_and_default_does_not_report_boolean_exhaustiveness` |
//! | An unresolved case variable does not produce a cascading pattern-required error. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/former_diagnostic_queries/switch_labels.rs::unresolved_case_variable_does_not_cascade_pattern_required` |
//! | The inherited-method closure exposed to body clients reuses a body-only edit and rechecks a signature edit. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::inherited_method_closure_reuses_body_only_edits_and_rechecks_signature_edits` |
//! | Raw, parameterized and non-class Java type references are distinguished. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::java_rawness_distinguishes_erased_parameterized_and_non_class_types` |
//! | Opted-in body queries share the converged inference result and lowering facts. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::opted_in_cyclic_body_shares_inference_and_lowering_result` |
//! | Java iteration on an array uses its element type without resolving a member. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::array_iteration_uses_array_element_without_a_member_call` |
//! | A numeric conditional is not a poly reference argument. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::numeric_conditional_is_not_retyped_as_a_poly_reference_argument` |
//! | A source write cancels an active file diagnostic query and the next revision recomputes its diagnostics. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::writing_an_input_cancels_running_type_diagnostics` |
//! | A changed body leaves another file's type-diagnostic memo reusable. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::editing_one_body_preserves_unrelated_type_diagnostics_memo` |
//! | An equal inferred return type backdates callers and a changed type invalidates them. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::unchanged_implicit_return_backdates_callers_and_changed_type_invalidates_them` |
//! | A recursive implicit return recovers when its cyclic edge is removed. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::implicit_return_recovers_after_a_cycle_is_broken` |
//! | Uncached inference returns the same types and resolutions as cached inference. | incremental recomputation | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::uncached_inference_agrees_with_memo_and_is_not_the_memo` |
//! | Java detached arguments use invocation conversion, including rejection of implicit constant narrowing. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/detached.rs::invocation_conversion_does_not_narrow_an_integer_constant` |
//! | Detached Java arguments that declare an anonymous class are refused. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/detached.rs::detached_java_argument_accepts_simple_expression_and_rejects_anonymous_class` |
//! | Detached Kotlin bodies accept immutable bindings and refuse mutable bindings and body classes. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/detached.rs::detached_kotlin_body_distinguishes_val_var_and_local_classes` |
//! | Membership callbacks and their comparison operands have their inferred Kotlin types. | public API | REQ-9716 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::membership_infers_callback_and_comparison_expression_types` |
//! | Membership operators evaluate the right receiver before scheduling the left callback. | public API | REQ-9716 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::membership_evaluates_right_receiver_before_left_callback` |
//! | Expression evaluation schedules the left operand, right operand and completion in that order. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::eval_one_schedules_children_before_binary_completion` |
//! | Expression completion promotes typed Java numeric operands. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::post_expr_uses_inferred_operands_for_java_numeric_promotion` |
//! | The worklist records types for a nested binary expression and its enclosing operation. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::worklist_types_both_nested_arithmetic_operands_and_root` |
//! | Call completion records the selected declaration and ignores non-call expressions. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::post_call_args_records_selected_method_and_ignores_non_call` |
//! | Only Java field initializer bodies have a written field target. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/expressions.rs::java_field_target_applies_only_to_initializer_bodies` |
//! | Changed-signature inference keeps its results distinct from the ordinary inference memo. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::changed_method_result_is_visible_to_new_inference_only` |
//! | A binary member has no source body. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::binary_members_have_no_source_body` |
//! | An added overload loses only calls for which it displaces the original selection. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::new_overload_loses_only_calls_it_can_steal` |
//! | Moved-call checking accepts in-range argument positions and refuses absent ones. | pure data structure or algorithm | REQ-9419 | `tests/crates/vlie-inference-bodies-tests/src/changed_signature.rs::moving_a_call_checks_that_written_arguments_exist` |
//! | A Java anonymous-class body is classified as possibly cyclic. | public API | REQ-2201 | `tests/crates/vlie-inference-bodies-tests/src/former_query_cycles.rs::a_body_declaring_an_anonymous_class_may_cycle` |
//! | Source Java and Kotlin bodies select the acyclic or fixpoint query observable in Salsa events. | incremental recomputation | REQ-2201 | `tests/crates/vlie-inference-bodies-tests/src/query.rs::inference_dispatch_selects_acyclic_or_fixpoint_query` |
//! | Each implicit-return cycle member reports consistently across query order. | incremental recomputation | REQ-6051 | `tests/crates/vlie-inference-bodies-tests/src/former_query_cycles.rs::implicit_recursion_reports_every_member_whatever_is_inferred_first` |
//! | Breaking and restoring an implicit-return cycle updates all affected files. | incremental recomputation | REQ-1039 | `tests/crates/vlie-inference-bodies-tests/src/former_query_cycles.rs::declaring_one_return_type_breaks_and_reverting_restores_the_cycle` |
//! | Java field initializers read normalized written nullability. | public API | REQ-2004 | `tests/crates/vlie-inference-bodies-tests/src/former_entry.rs::java_field_initializer_reads_normalized_written_target` |
//! | The inference result retains a selected call declaration. | public API | REQ-2200 | `tests/crates/vlie-inference-bodies-tests/src/former_body_inference/body_shapes.rs::call_resolution_populated` |
//! | The inference result retains a selected field declaration. | public API | REQ-2200 | `tests/crates/vlie-inference-bodies-tests/src/former_body_inference/body_shapes.rs::field_access_resolution_populated` |
//! | The inference result retains a selected method-reference declaration. | public API | REQ-2200 | `tests/crates/vlie-inference-bodies-tests/src/former_body_inference/body_shapes.rs::method_ref_resolution_populated` |
//! | Captured receiver types preserve each of their declared bounds. | public API | REQ-2060 | `tests/crates/vlie-inference-bodies-tests/src/former_body_inference/receiver_types.rs::wildcard_capture_preserves_the_declared_upper_bound_shape` |
//! | Type-use and declaration annotations before a Java array qualify the element and array respectively. | pure data structure or algorithm | REQ-2004 | `tests/crates/vlie-inference-tests/tests/restored/java_nullability_checks.rs::java_source_null_marked_reference_array_enhances_element_type` |
//! | A bare Java type variable under `@NullMarked` keeps its argument's nullability while explicit non-null and JSR-305 qualifiers require `T & Any`. | pure data structure or algorithm | REQ-2004 | `tests/crates/vlie-inference-tests/tests/restored/java_nullability.rs::null_marked_keeps_a_bare_variable_distinct_from_explicit_non_null` |
//! | Deep owner substitution and renaming leave no variable of the original owner. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-tests/tests/restored/context.rs::map_owner_type_params_survives_deep_nesting` |
//! | A proper outer fixation constrains variables inside nested result bounds. | pure data structure or algorithm | REQ-2409 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs::kotlin_fixation_constrains_other_nested_variables` |
//! | Schema properties retain inherited receiver arguments and scalar or column types. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-inference-tests/tests/it/dataframe_schema.rs::generated_schema_property_types_follow_inherited_receiver_arguments` |
//! | Configured schema operations construct ordered columns and group key and source schemas. | pure data structure or algorithm | REQ-8491 | `tests/crates/vlie-inference-tests/tests/it/dataframe_refinement.rs::dataframe_refinement_constructs_and_groups_columns` |
//! | A source shift preserves schema identity and backdates cross-file readers. | incremental recomputation | REQ-8538 | `tests/crates/vlie-inference-tests/tests/it/dataframe_refinement.rs::dataframe_schema_identity_backdates_cross_file_reader` |
//! | Occurrence checks see inference variables in every compound type position. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/it/constraint_substitution.rs::compound_mentions_checks_every_position` |
//! | Fixed inference variables are substituted in every compound type position while preserving occurrence nullability. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/it/constraint_substitution.rs::compound_substitution_replaces_fixed_variables` |
//! | A selected inference variable is replaced throughout compound types. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/it/constraint_substitution.rs::compound_replace_var_rewrites_all_occurrences` |
//! | Owner substitution rewrites compound bounds while preserving capture self-placeholders. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/it/constraint_substitution.rs::compound_owner_substitution_rewrites_bounds` |
//! | Platform occurrences retain warning projections in owner and inference substitution. | pure data structure or algorithm | REQ-7460 | `tests/crates/vlie-inference-tests/tests/it/constraint_substitution.rs::platform_occurrence_preserves_warning_projection` |
//! | A Kotlin flexible Java reference array projects back to a JVM array type for Java readers. | pure data structure or algorithm | REQ-7460 | `tests/crates/vlie-inference-tests/tests/it/java_type_views.rs::flexible_java_reference_array_maps_to_jvm_array` |
//! | Positional declaration renaming keeps each occurrence's nullability. | pure data structure or algorithm | REQ-2443 | `tests/crates/vlie-inference-tests/tests/restored/context.rs::declaration_renaming_preserves_occurrence_nullability` |
//! | Final fixup replaces solved and unsolved inference variables in every compound type position. | pure data structure or algorithm | REQ-2204, REQ-2401 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::fixup_substitutes_inference_variables_in_every_compound_position` |
//! | Final fixup settles a definitely non-null intersection when its inference variable is resolved or missing. | pure data structure or algorithm | REQ-2204, REQ-2401 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::fixup_settles_a_definitely_non_null_inference_variable` |
//! | Wildcard containment retries with stripped nullability when platform nullability occurs inside an intersection or captured bound. | pure data structure or algorithm | REQ-8473 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::bounded_argument_retries_nullability_inside_intersection_and_capture` |
//! | Checked-exception diagnostics preserve handler, rethrow, resource, and lambda scopes in traversal order. | pure data structure or algorithm | REQ-2903 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_walk_preserves_scoped_diagnostics` |
//! | Inference reports a checked throw deeper than the recursion budget on a default-size stack. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_walk_reports_deep_throw_on_default_stack` |
//! | A `try` body deeper than the recursion budget yields its thrown set on a default-size stack. | property over generated input | REQ-2202 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::checked_exception_thrown_set_reaches_deep_call_on_default_stack` |
//! | A type is closed only when no subtype can exist beyond the listed ones. | pure data structure or algorithm | REQ-9204 | `tests/crates/vlie-inference-tests/tests/it/known_subtypes.rs::final_sealed_and_private_java_types_are_closed` |
//! | A method body edit does not run `known_subtypes` again. | incremental recomputation | REQ-9204 | `tests/crates/vlie-inference-tests/tests/it/known_subtypes.rs::editing_a_method_body_runs_the_query_no_more` |
//! | A generic method reference records a projected SAM with no invocation-local capture or error type. | pure data structure or algorithm | REQ-2401 | `tests/crates/vlie-inference-tests/tests/it/java_callback_captures.rs::java_method_reference_projects_wildcard_result_before_fixup` |
//! | An overloaded method reference accepts an inferred boxed input by unboxing and widening and records the invocation result. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/it/java_callback_captures.rs::java_overloaded_method_reference_unboxes_and_widens` |
//! | Upward projection of a recursive wildcard capture projects self-placeholders to `?` so covariant interface `clone()` propagates its substituted return type. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/it/java_covariant_clone.rs::covariant_clone_on_recursively_bounded_wildcard_receiver` |
//! | Projecting an outer capture preserves an unprojected nested capture's same-key self-placeholder. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::unprojected_nested_capture_preserves_same_key_self_placeholder` |
//! | Projecting mutually bounded captures meets each once and leaves none of them. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_resolve.rs::projecting_mutually_bounded_captures_meets_each_once` |
//! | Projecting an invocation's captures leaves an expression's captures with their whole cycle. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_resolve.rs::projecting_an_invocations_captures_keeps_an_expressions_whole_group` |
//! | Closing a capture keeps a sibling the target type names. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_capture_keeps_the_sibling_the_target_keeps` |
//! | Closing mutually bounded captures ends and leaves none of them. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_cycle_of_captures_leaves_none_of_them` |
//! | Closing a capture projects a position that leads back to it to `?`, or to `Object` inside an array. | pure data structure or algorithm | REQ-9714 | `tests/crates/vlie-inference-tests/tests/restored/walk_solve.rs::closing_a_capture_projects_each_position_that_leads_back_to_it` |
//! | The least containing argument of a mutually bounded capture names whole captures. | pure data structure or algorithm | REQ-2446 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::least_containing_argument_of_a_mutually_bounded_capture_names_whole_captures` |
//! | A capture whose bounds are one type is that type for the parameters declared after it. | pure data structure or algorithm | REQ-6890 | `tests/crates/vlie-inference-tests/tests/it/java_captured_wildcard_calls.rs::an_exact_capture_is_its_bound_for_the_parameters_declared_after_it` |
//! | A call an unresolved argument leaves open has the error type. | pure data structure or algorithm | REQ-4657 | `tests/crates/vlie-inference-tests/tests/it/java_unresolved_arguments.rs::a_call_an_unresolved_argument_leaves_open_has_the_error_type` |
//! | A call an unresolved argument leaves decided keeps its type. | pure data structure or algorithm | REQ-4657 | `tests/crates/vlie-inference-tests/tests/it/java_unresolved_arguments.rs::a_call_an_unresolved_argument_leaves_decided_keeps_its_type` |
//! | Resolved arguments select their overload in the phase that applies it. | pure data structure or algorithm | REQ-4657 | `tests/crates/vlie-inference-tests/tests/it/java_unresolved_arguments.rs::a_resolved_argument_selects_across_phases` |
//! | A collection-bounded receiver selects `Iterable.intersect` with the common element type instead of an array overload. | pure data structure or algorithm | REQ-5858 | `tests/crates/vlie-inference-tests/tests/it/body_inference.rs::collection_bounded_receiver_intersect_selects_iterable_extension` |
//! | Iterable extrema select library declarations with the correct result nullability. | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-inference-tests/tests/it/body_inference.rs::iterable_extrema_select_declarations_with_correct_nullability` |
//! | Iterable extrema skip the compatibility declaration hidden at every supported API version. | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-inference-tests/tests/it/body_inference.rs::iterable_extrema_skip_the_hidden_compatibility_declaration` |
//! | Kotlin fork-point resolution commits the first consistent branch by backtracking and preserves declared-bound attribution when every branch violates a declared bound. | pure data structure or algorithm | REQ-6054, REQ-6055, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_solver_forks.rs::fork_point_picks_first_consistent_branch_and_backtracks_on_contradiction` |
//! | `KotlinCompletionMode::Full` commits fork points, fixes return-type variables, and pins uninferred variables to `Error`. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs::kotlin_full_mode_resolves_forks_fixes_return_vars_and_pins_uninferred_to_error` |
//! | `KotlinCompletionMode::Partial` leaves return-type and linked variables open, preserves satisfiable forks, and detects unsatisfiable forks. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs::kotlin_partial_mode_skips_return_vars_preserves_forks_and_detects_fork_contradiction` |
//! | `KotlinCompletionMode::UntilFirstLambda` commits fork points, fixes input variables, and holds non-function upper-bounded postponed outputs open. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs::kotlin_until_first_lambda_mode_resolves_forks_fixes_inputs_and_holds_non_function_outputs` |
//! | `KotlinCompletionMode::PclaPostponedCall` commits fork points, fixes constrained variables, and leaves unconstrained or declared-bound-only variables open. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs::kotlin_pcla_postponed_call_mode_resolves_forks_fixes_constrained_and_leaves_unconstrained_open` |
//! | K2's completion-mode calculator selects `Full` versus `Partial` by return-type variance and integer-literal bounds. | pure data structure or algorithm | REQ-6053, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_completion.rs::completion_mode_calculator_follows_k2_variance_and_ilt_rules` |
//! | A diamond gives a thrown class parameter the `throws` bound for a class read from a class file and not for one read from source or the source path. | configuration, project-model or command-line parsing | REQ-5888 | `tests/crates/vlie-inference-tests/tests/it/java_diamonds.rs::a_source_path_class_is_source_only_to_the_compilation_that_reads_it_there` |
//! | K2's direction calculator classifies contravariant-only, covariant, mixed, and transitive return-type positions deterministically. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_direction_calculation.rs::resolve_direction_classifies_contravariant_covariant_mixed_and_transitive_positions` |
//! | A Kotlin type variable occurring only contravariantly in the return type resolves from its upper bounds first. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_direction.rs::contravariant_only_variable_resolves_from_upper_bounds_first` |
//! | An unknown upper bound leaves the known ones to decide, wherever it stands among them. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs::an_unknown_upper_bound_leaves_the_known_ones_to_decide` |
//! | A definitely non-null variable reduces to bounds of its variable and never equals a nullable type. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs::a_definitely_non_null_variable_reduces_to_bounds_of_its_variable` |
//! | An instantiation bounds the variable that a declared bound of the instantiated one names. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_constraint_policy.rs::an_instantiation_bounds_the_variable_that_a_declared_bound_names` |
//! | Completed builder calls publish type arguments even without body constraints. | pure data structure or algorithm | REQ-8467 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::completed_builder_without_body_bounds_publishes_its_type_arguments` |
//! | Joined builder constraints retain enclosing argument attribution and omit error types. | pure data structure or algorithm | REQ-8466 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::joined_builder_bounds_preserve_argument_source_and_ignore_error_types` |
//! | Java generic invocation completion publishes the result of a deferred lambda. | pure data structure or algorithm | REQ-5831 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::java_generic_lambda_publishes_completed_return_type` |
//! | Rejected PCLA trials restore body state. | pure data structure or algorithm | REQ-8466 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::rejected_pcla_trial_restores_body_state` |
//! | Nested builders retain related types and incorporation work grows polynomially. | pure data structure or algorithm | REQ-8466, REQ-9311 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::nested_builder_incorporation_steps_grow_polynomially` |
//! | A nullable parameter binds its postponed variable to the argument's type besides null. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::extract_postponed_bindings_leaves_null_to_a_nullable_parameter` |
//! | A lambda with a result that the enclosing call completes binds no variable of its own. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-call-completion-tests/src/branches.rs::nested_lambda_results_bind_only_after_incomplete_calls_are_removed` |
//! | Kotlin upper-bound GLB produces canonical intersections across bound permutations and normalizes meet nullability. | pure data structure or algorithm | REQ-2403, REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_upper_glb.rs::upper_glb_is_canonical_across_permutations_and_normalizes_meet_nullability` |
//! | Kotlin integer literal types approximate inside the solver through `KotlinPolicy::approximate` to a fitting upper bound or their default (`Int` / `UInt`). | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_integer_literal_constraints.rs::integer_literal_type_approximates_inside_solver_through_policy_approximate` |
//! | Kotlin integer-literal reduction handles Kotlin and Java `Comparable`, decomposes compound wrappers, and rejects non-supertype non-ground targets. | pure data structure or algorithm | REQ-8499 | `tests/crates/vlie-inference-tests/tests/it/kotlin_integer_literal_constraints.rs::integer_literal_reduction_covers_java_comparable_decompositions_and_rejections` |
//! | Nested integer-literal approximation is stack-safe on deeply nested compound types and memoizes shared-subtree DAGs. | property over generated input | REQ-9889 | `tests/crates/vlie-inference-tests/tests/it/kotlin_integer_literal_constraints.rs::nested_literal_approximation_is_stack_safe_on_deep_types_and_memoizes_shared_dags` |
//! | Kotlin captured types approximate to their supertype in covariant positions. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs::captured_type_approximates_in_covariant_positions` |
//! | Kotlin captured types approximate to their subtype in contravariant positions. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs::captured_type_approximates_in_contravariant_positions` |
//! | Kotlin captured types in invariant arguments project to use-site `out`/`in` projections or star projections. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs::captured_type_approximates_in_invariant_positions` |
//! | Kotlin captured-type approximation keeps the captured type when approximating would contradict a direct bound, cross-variable constraint, or pending fork point. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs::captured_type_is_kept_when_approximation_contradicts_a_bound` |
//! | Structural captured-type approximation traverses deeply nested types iteratively on the heap while bounding nested capture-bound unfolding and recursive self-placeholders. | property over generated input | REQ-6055, REQ-9889 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_approximation.rs::captured_type_approximation_handles_deep_nesting_and_respects_capture_depth_limit` |
//! | Post-solve declared-bound checking records each distinct violating type parameter at most once (`K10005`), respects intersection nullability, and skips unresolved bounds. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_solved_bounds.rs::solved_approximated_argument_violating_declared_bound_is_flagged_as_declared_bound` |
//! | Recorded `kotlinc` verdicts on the captured-type gold fixtures match their fixture source hashes. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/it/kotlin_capture_constraints.rs::captured_type_gold_fixture_verdicts_match_source` |
//! | Star wildcard containment checks every component of an intersection supertype. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::star_within_upper_bound_checks_every_intersection_component` |
//! | Kotlin captured-type and intersection nullability separates all-nullable intersections from mixed nullable/non-null intersections. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::kotlin_captured_intersection_nullability_respects_all_nullable_vs_mixed` |
//! | Kotlin star capture preserves intersection nullability for all-nullable versus mixed bounds while Java capture retains `java.lang.Object`. | pure data structure or algorithm | REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::kotlin_star_capture_preserves_all_nullable_vs_mixed_intersection_nullability` |
//! | Distinct joined Kotlin invocations allocate unique `CaptureSite::JoinedArgument` identities and unresolved declared bounds emit no `K10005`. | pure data structure or algorithm | REQ-6054, REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::joined_kotlin_invocations_mint_distinct_argument_capture_sites` |
//! | Kotlin result-type substitution keeps widened and error/unconstrained solutions while projecting transient captures on direct and joined calls. | pure data structure or algorithm | REQ-2415, REQ-6055 | `tests/crates/vlie-inference-tests/tests/restored/walk.rs::kotlin_result_type_preserves_widened_error_and_projected_captures` |
//! | Symmetric invariant generic comparisons stay linear via memoization even after a reused checker's memo cache saturates. | pure data structure or algorithm | REQ-9311 | `tests/crates/vlie-inference-tests/tests/restored/subtype_checker.rs::saturated_memo_stays_linear_on_fresh_deep_invariant_generics` |
//! | Shared SAM descriptor adaptation erases raw functional interface signatures and preserves partially resolved wildcard bounds. | pure data structure or algorithm | REQ-2401 | `tests/crates/vlie-inference-lowering-facts-tests/src/sam_conversions.rs::sam_descriptor_adaptation_erases_raw_targets_and_preserves_partial_wildcard_bounds` |
//! | Uncertain delegated member conflicts propagate uncertainty to matching override slots and subclasses. | pure data structure or algorithm | — | `tests/crates/vlie-inference-tests/tests/it/override_delegation_uncertainty.rs::uncertain_delegated_conflict_propagates_to_slot_and_subclass` |
//!
//! # Public API and branch inventory
//!
//! The body-owned public entry points are mapped below. Reexports have
//! their deciding implementation in the named owner and use that owner's
//! focused tests. The body companion additionally holds facade witnesses
//! that exercise the real inference driver with source inputs.
//!
//! - `lib.rs` dispatches `inference`, `inference_uncached`,
//!   `body_may_cycle`, `body_inference_with_facts` and
//!   `body_lowering_facts`. The dispatcher-event, uncached-equality,
//!   anonymous/local-class and declared/omitted Kotlin result tests, and
//!   shared-facts tests cover dispatch and memo selection. Capture
//!   completion, including opt-in facts for a cyclic captured-write
//!   body, has partial witnesses in the mixed capture and lowering-facts
//!   suites. A separate witness must confirm the complete cyclic-facts
//!   result itself because the ordinary capture test does not enable
//!   fact collection.
//! - `implicit_return`, `ImplicitReturn::ty`, `is_acyclic`,
//!   `fn_inferred_return_type`, `property_type_from_body`,
//!   `inferred_member_return_type`, `implicit_declaration_name` and
//!   `implicit_read_reports_cycle` have direct body-query witnesses for
//!   acyclic and recursive reads, edits, property/getter names and JVM
//!   projection. Remaining branches in the graph traversal include
//!   noncyclic forwarding through a class initializer, a nested error
//!   type depending on several read edges and a viewed common-file
//!   declaration. Those require a class-initializer or cross-compilation
//!   fixture that identifies the exact read edge, because an emitted
//!   recursion diagnostic alone does not distinguish it.
//! - `solved_method_type_args` checks call presence and parameter owner;
//!   `java_class_type_rawness` distinguishes raw, instantiated and
//!   nonclass types. `type_node_for_java_source` and
//!   `type_node_for_kotlin_source` check primitive and reference positions.
//!   Nested type argument conversion belongs to `vlie-type-views`, since
//!   these entry points convert only the outer node.
//! - `type_diagnostics` has file-aggregation, cancellation, independent
//!   memo, cyclic-recovery and configured post-pass witnesses.
//!   `set_memo_capacity` has an actual eviction witness. Its pool sizes
//!   are calculated by `MemoBudget`; `cycle_initials` is process-wide
//!   telemetry and cannot attribute a seed count to a particular test
//!   running concurrently. Query-dispatch and cycle-convergence tests
//!   verify the observable contract that the counter describes.
//! - `schema_source_location` rejects a nonschema owner, out-of-range
//!   column and stale producer. The existing dataframe source-shift
//!   witness checks a successful navigation anchor. A forwarded column
//!   chain and reordered obsolete identity are separate cases that need
//!   a schema-producer input through the dataframe extension contract.
//! - `InferredFacts::switch_is_enhanced` uses the real inferred selector
//!   for enhanced and classic switch statements and rejects a non-switch
//!   expression. `for_loop_takes`, `callables_applicable_to_call` and
//!   `kotlin_nameable_parameters` are body facade entry points over
//!   decisions in `vlie-inference-expressions`. The nameable-parameter
//!   wrapper directly checks inferred arguments, and the owner tests
//!   exercise iterator selection and callable applicability. The
//!   body-level `for_loop_takes` wrapper only chooses the worklist
//!   implementation; its decision is in the expression owner, and a
//!   direct wrapper integration witness is still missing.
//! - The `member_function` facade uses the lower context owner for
//!   source, local and anonymous member bodies and binary or absent
//!   source declarations.
//!   `inference_with_changes` keeps speculative results separate from
//!   normal memos, including the lexical creator. `moved_calls` covers
//!   written and added arguments, missing written positions, applicable
//!   rivals, inaccessible owners and Java/Kotlin import precedence.
//!   `new_overload.rs` detects an added overload stealing an existing
//!   call. The remaining alternate constructor and unbound callable
//!   reference paths require a declaration-reference witness, since a
//!   method invocation cannot distinguish the two reference searches.
//!   The Kotlin local-function shadow branch and imported equal-scope
//!   resolution need direct competitors to cover the separate decisions.
//! - `detached_java.rs` and `java_argument.rs` check ordinary and
//!   anonymous-class arguments, invocation conversion and checked
//!   exceptions. The method-reference case where a default constructor
//!   cannot accept a SAM's parameters requires a detached reference with
//!   that explicit descriptor to distinguish selection from argument
//!   attribution.
//! - `entry.rs` owns `walk_body`, `java_field_type`,
//!   `omitted_result_type`, `kotlin_written_return_ty`,
//!   `kotlin_declared_return_ty`, `maybe_emit_null_return`,
//!   `maybe_emit_return_platform_coercion`, `bind_context_params` and
//!   `infer_param_default`. The body-shape, Kotlin nullability and
//!   argument-default suites exercise normal entry. `detached_kotlin_inference`
//!   directly excludes mutable locals and classes. Explicit return-type
//!   comparison, malformed parameter patterns, default parameter recovery,
//!   receiver/context-parameter bindings and platform-return language
//!   version gates are separate incomplete branches; these require
//!   written-return, parameter, or compiler-version inputs rather than
//!   just another body walk through a literal.
//! - `call_entry.rs` owns `post_call_args`, `infer_call_combine`,
//!   `infer_for_each` and `retype_poly_argument_in_place`. Tests exercise
//!   selection, ignored non-call, array iteration, generic calls,
//!   Kotlin constructor delegation spread and contextual integer
//!   arguments, source alias and Java flexible-array builder
//!   inference, overloads, and exclusion of numeric conditionals.
//!   Remaining
//!   uncovered decisions include selected PCLA stub receivers, late
//!   unchecked invocation erasure, static companion property dispatch,
//!   imported callable values and conditional poly-reference arm
//!   retyping. Each needs its own bound/receiver context; ordinary
//!   selected-call cases would not distinguish these decisions.
//! - `expr/eval.rs` schedules children and expected types; `expr/post.rs`
//!   settles typed children. `infer_expr`, `eval_one`, `post_expr` and
//!   `run_worklist` have direct witnesses. Remaining post-step branches
//!   include incomplete qualifier recovery, static nested construction,
//!   diamond anonymous failure, primitive synchronized locks, unchecked
//!   compound concatenation and annotation primitive-array expectation.
//!   The relevant source shape must expose the subexpression's own type
//!   or report position to check each decision. `expr/mod.rs` only
//!   reexports the three routines.
//! - `worklist_walk.rs` implements `WorklistWalk` for these operations.
//!   `assume_expr_non_null` and Elvis null assumptions update the flow
//!   state; nested `try`/`finally` paths update deferred return exits.
//!   These still need explicit null-contract and exit-flow witnesses,
//!   since an ordinary arithmetic worklist walk exercises no refinement.
//!
//! The remaining branches above are coverage gaps tracked by #4281.
//! Binary fixture migration is tracked by #4279. A test that checks
//! an adjacent diagnostic or a successful complete body does not by
//! itself demonstrate that those paths are covered.

pub mod call_entry;
mod changed_signature;
mod detached_java;
pub mod entry;
pub mod expr;
mod java_argument;
mod moved_calls;
mod new_overload;
pub mod worklist_walk;

/// Match and switch exhaustiveness flow facts.
pub use vlie_inference_branch_coverage::flow_match;
/// Inference and type-system work counters.
pub use vlie_inference_interface::counters;
/// Compiler-independent semantic type observations.
pub use vlie_inference_lowering_facts::type_records;
/// Value-based and identity-requiring type predicates.
pub use vlie_type_hierarchy::identity;

pub use changed_signature::{
    BodyWithChanges, ChangedArgument, ChangedCall, ChangedMethod, ChangedSignatures, NewOverload,
    inference_with_changes, member_function, moved_calls,
};
pub use detached_java::{DetachedArgument, detached_java_argument};
pub use entry::detached_kotlin_inference;
pub use vlie_inference_context::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion,
    CoercionKind, InferenceStage, LoweringInvocation, LoweringLambdaReceiver,
    LoweringReferenceSite, is_subtype_in_scope,
};
pub use vlie_inference_dataframe_kotlin::dataframe_enabled;
pub use vlie_inference_dataframe_kotlin::schema_properties;
pub use vlie_inference_expressions::iteration_and_component_conventions::operator_functions;
pub use vlie_inference_member_attribution::implicit_receiver_queries::{
    ImplicitReceivers, implicit_receivers_at,
};
pub use vlie_type_display::{TypePart, TypePrinter};
pub use vlie_type_hierarchy::{
    KnownSubtypes, KotlinSealedSubtypes, body_class_named, bound_is_erroneous,
    declared_bounds_as_written, direct_supertypes, file_named_types, is_raw_class_type,
    known_subtypes, kotlin_sealed_subtypes, lexically_enclosing_class, parameterized_supertypes,
    resolve_body_class_member_type, resolve_callee_in_body, resolve_name_in_body,
    resolve_name_in_body_any, resolve_type_ref_with_owner, supertypes_resolved,
    type_parameter_upper_bounds, warm_subtypes, workspace_subtypes,
};
pub use vlie_type_nullability_java::java_null_marked;
pub use vlie_type_overrides::{
    Comparer, DelegatedMember, InheritedConflict, InheritedConflictReason, InheritedImplementation,
    InheritedMethod, InheritedMethodClosure, MemberOverrides, MemberSlot, OverrideTable,
    ParameterizedCollision, ParameterizedCollisionKind, SignatureMatch, SuperAccess, TableMember,
    TableParameter, UnimplementedAbstract, deprecation_checked_overrides,
    first_unimplemented_abstract, inherited_interface_conflicts,
    inherited_interface_implementations, inherited_method_closure, intersection_conflict,
    kotlin_super_candidates, overridden_methods, override_table, parameterized_collisions,
};
pub use vlie_type_relations::functional::is_functional_interface;
pub use vlie_type_relations::inline_argument::{InlineCallee, inline_argument_kind};
pub use vlie_type_relations::member_parameters::{
    MemberParameters, MemberRef, adapt_member_type, clash_parameters, erased_parameter_names,
    erased_parameter_names_given, implementation_return_substitutable, kotlin_member_type,
    member_field_type, member_parameters, member_throws, method_type_param_names,
    parameter_erasure, parameter_erasure_name, potentially_ambiguous, resolve_member_type_ref,
    same_parameter_erasures, type_variable_parameters,
};
pub use vlie_type_relations::subtype_checker::undeclared_jvm_interfaces;
pub use vlie_type_relations::{
    ReturnSubstitution, SubtypeChecker, boxed_primitive_of, is_unconditional_pattern_match,
    is_unconditionally_exact_primitive, pattern_subtype_applicable, tests_castable_type,
    tests_non_reifiable_type, tests_unconditional_pattern,
};
pub use vlie_type_views::{canonicalize_identities_in_view, is_kotlin_function_type, primitive_of};

/// Whether a Kotlin `for` in the body of `func` can loop over `iterable` of type `ty`.
pub fn for_loop_takes<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    iterable: vlie_hir_queries::ExprId<'db>,
    ty: vlie_type_model::Type<'db>,
) -> bool {
    vlie_inference_expressions::iteration_and_component_conventions::for_loop_takes::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, inference, iterable, ty)
}

/// Checks each callable candidate's applicability to `call` in `func`.
pub fn callables_applicable_to_call<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: vlie_hir_queries::FunctionLoc<'db>,
    call: vlie_hir_queries::ExprId<'db>,
    receiver: Option<vlie_type_model::Type<'db>>,
    candidates: &[(
        vlie_hir_queries::MemberId<'db>,
        vlie_inference_receiver_lookup::extension_declarations::ExtensionKind,
    )],
) -> Vec<bool> {
    vlie_inference_expressions::callable_applicability::callables_applicable_to_call::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, call, receiver, candidates)
}
pub use vlie_inference_callback_attribution::function_throws::function_type_throws;
pub use vlie_inference_candidate_mapping::extension_overload_mapping::{
    ExtensionOverload, extensions_accepting,
};
pub use vlie_inference_expression_disambiguation::extension_overload_candidates::extension_overloads;
pub use vlie_inference_expressions::named_arguments::kotlin_value_parameters;
pub use vlie_inference_receiver_lookup::extension_declarations::ExtensionKind;

inventory::submit! {
    vlie_inference_interface::body_inference_hooks::BodyInferenceProvider {
        anonymous_supertype: |db, func, anon_index| {
            inference_cyclic(db, func).anonymous_supertype(anon_index)
        },
        omitted_member_type,
        inferred_member_return_type,
        fn_inferred_return_type,
        property_type_from_body,
        declared_member_function,
        as_viewed,
        inference_cyclic,
        first_stage_inference,
        completed_lexical_ancestor,
        implicit_return_is_acyclic: |db, func| implicit_return(db, func).acyclic,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::LoweringInferenceProvider {
        body_inference_with_facts,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::CallbackThrownProvider {
        callback_thrown: vlie_inference_diagnostics::checked::callback_thrown,
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::SamSignatureProvider {
        sam_function_shape: |ty, ctx| {
            vlie_inference_overload_applicability::functional_descriptors::function_type(ty, ctx)
                .map(|f| (f.receiver, f.params, f.ret, f.suspend))
        },
    }
}

inventory::submit! {
    vlie_inference_context::walk_query_hooks::ResolveHooksProvider {
        resolve_type_ref_in_body_scope: vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope,
        kotlin_member_hidden: vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden,
        resolve_narrow_target: |ctx, expr| {
            vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target::<crate::worklist_walk::WorklistWalk>(
                ctx, expr,
            )
        },
    }
}

pub(crate) fn fixup_result<'db>(
    ctx: vlie_inference_context::InferenceContext<'db>,
) -> vlie_hir_queries::InferenceResult<'db> {
    ctx.fixup_with_lowering_facts(
        Vec::new(),
        vlie_inference_type_attribution::lambda_values::discarded_lambda_values,
        vlie_inference_lowering_facts::extract_lowering_facts,
    )
    .0
}

/// The type arguments inference solved for the own type parameters of the
/// method or constructor `member_index` of `owner`, which the call `expr` in
/// a body of the file `from` selected. `None` where the call solved none for
/// them.
pub fn solved_method_type_args<'a, 'db>(
    db: &'db dyn Db,
    from: vlie_core::FileId,
    inference: &'a vlie_hir_queries::InferenceResult<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<&'a [vlie_type_model::Type<'db>]> {
    let solved = inference.method_type_args(expr)?;
    let own = vlie_hir_queries::method_type_param_owner(db, from, owner, member_index)?;
    (solved.owner == own).then_some(&*solved.args)
}

/// The class a Java class type written in the body of `lexical` names, and
/// whether the type it denotes is raw (JLS 4.8): a generic class named
/// without type arguments, or a non-static member class whose enclosing type
/// is raw. A qualifier the reference writes gives the enclosing type, so
/// `Out.Mid` names `Out` raw, while an enclosing class the reference doesn't
/// write is the one the scope supplies (JLS 6.5.5.1): `Mid` in the body of
/// `Out<T>` is `Out<T>.Mid`, and in a class that extends `Out` raw or that
/// imports `Mid`, `Mid` is raw. `lexical` is `None` for a reference outside
/// every class body. `None` when the reference names no class.
pub fn java_class_type_rawness<'db>(
    db: &'db dyn Db,
    import_map: &vlie_name_resolution::import_map::FileImportMap<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    lexical: Option<vlie_salsa::TypeId<'db>>,
) -> Option<(vlie_salsa::TypeId<'db>, bool)> {
    let ty = vlie_type_hierarchy::resolve_type_ref_with_owner(db, import_map, type_ref, lexical);
    match ty.kind(db) {
        vlie_type_model::TypeKind::Applied { base, .. } => {
            let view = vlie_declaration_index::ClassViewKey::of_file(db, import_map.file);
            Some((*base, vlie_type_hierarchy::is_raw_class_type(db, view, ty)))
        }
        _ => None,
    }
}

use std::sync::Arc;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{FunctionLoc, InferenceResult, file_functions, function_body};
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, SourceFile, TypeId};

use vlie_inference_context::InferenceContext;

/// How many times a Salsa cycle forced a fixpoint seed this process.
///
/// Mutually recursive bodies form Salsa cycles, and cycle recovery interacting
/// with cross-thread query blocking is the one place a parallel run can differ
/// from a serial one in *results* rather than timing. A counter makes "did
/// parallelism change the cycle behavior" answerable in one run: on pmd it
/// reads 3 at every job count, which is what ruled cycles out as the cause of
/// that project's parallel regression.
pub fn cycle_initials() -> u64 {
    vlie_inference_interface::counters::cycle_seeds()
}

/// Internal memo payload for cycle-safe queries that optionally retain
/// [`BodyLoweringFacts`] when the owning file opts in via
/// `SourceFile::collect_lowering_facts`.
#[derive(Clone, PartialEq)]
struct BodyInferenceMaybeFacts<'db> {
    result: Arc<InferenceResult<'db>>,
    facts: Option<Arc<BodyLoweringFacts<'db>>>,
}

/// Cycle-recovery initial value: returns an empty `InferenceResult` so that
/// mutually recursive function bodies can converge without an infinite loop.
fn infer_body_maybe_facts_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&BodyInferenceMaybeFacts<'db>>,
    _func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    vlie_inference_interface::counters::record_cycle_seed();
    BodyInferenceMaybeFacts {
        result: Arc::new(InferenceResult::empty()),
        facts: None,
    }
}

/// The omitted type of a Kotlin expression body.
#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
pub struct ImplicitReturn<'db> {
    ty: Option<vlie_type_model::Type<'db>>,
    source: ImplicitTypeSource<'db>,
    /// The body has a tail type and every dependency is proven acyclic.
    /// Neither a return seed nor an empty inference seed proves this.
    acyclic: bool,
}

impl<'db> ImplicitReturn<'db> {
    /// The inferred type, when a type is available.
    pub fn ty(&self) -> Option<vlie_type_model::Type<'db>> {
        self.ty
    }

    /// Whether this return type and its dependencies are proven acyclic.
    pub fn is_acyclic(&self) -> bool {
        self.acyclic
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, salsa::SalsaValue)]
enum ImplicitTypeSource<'db> {
    /// Every implicit type the body reads.
    Body,
    /// The implicit type a property's value forwards, if it forwards one.
    Property(Option<FunctionLoc<'db>>),
}

impl<'db> ImplicitTypeSource<'db> {
    fn reads<'a>(&'a self, inference: &'a InferenceResult<'db>) -> &'a [FunctionLoc<'db>] {
        match self {
            Self::Body => inference.implicit_returns_read(),
            Self::Property(read) => read.as_slice(),
        }
    }

    fn extend_reads(
        self,
        db: &'db dyn Db,
        body: FunctionLoc<'db>,
        pending: &mut Vec<FunctionLoc<'db>>,
    ) {
        match self {
            Self::Body => {
                pending.extend_from_slice(
                    completed_lexical_ancestor(db, body).implicit_returns_read(),
                );
            }
            Self::Property(read) => {
                pending.extend(read);
            }
        }
    }
}

fn implicit_return_cycle_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&ImplicitReturn<'db>>,
    _func: FunctionLoc<'db>,
) -> ImplicitReturn<'db> {
    vlie_inference_interface::counters::record_cycle_seed();
    ImplicitReturn {
        ty: None,
        source: ImplicitTypeSource::Body,
        acyclic: false,
    }
}

/// Acyclicity propagates from typed leaves. On a chain each query reads
/// only its direct callees, so even Salsa's dependency lists stay linear.
/// When a path may cycle, check membership from the recorded edges. A
/// caller of a recursive function need not itself be recursive.
#[salsa::tracked(cycle_initial = implicit_return_cycle_initial, returns(ref))]
pub fn implicit_return<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> ImplicitReturn<'db> {
    let bwsm = function_body(db, func);
    let Some(body_expr) = bwsm.body.body_expr else {
        return ImplicitReturn {
            ty: Some(vlie_type_model::Type::new_error(db)),
            source: ImplicitTypeSource::Body,
            acyclic: true,
        };
    };
    let inference = completed_lexical_ancestor(db, func);
    let tail = inference
        .expr_types
        .get(body_expr)
        .map(|ty| inferred_declaration_type(db, func, ty));
    // A property's value has a type of its own unless it forwards another. A
    // read of the property inside it is an error until that type is known, so
    // a type with an error inside may depend on any read: `val x = { x }` has
    // no type, not one that gains a layer each time it is inferred.
    let is_open = tail.is_some_and(|ty| {
        let is_nested = match ty.kind(db) {
            vlie_type_model::TypeKind::Error => false,
            vlie_type_model::TypeKind::Applied { args, outer, .. } => {
                !args.is_empty() || outer.is_some()
            }
            _ => true,
        };
        is_nested && ty.has_error(db)
    });
    let forwards = is_property_body(db, func) && !is_open;
    let source = if forwards {
        let mut value = body_expr;
        while let Some(tail) = vlie_inference_diagnostics::block_value(&bwsm.body, value) {
            value = tail;
        }
        let forwarded = inference
            .implicit_return_read(value)
            .filter(|read| !read.smart_cast)
            .map(|read| read.function);
        ImplicitTypeSource::Property(forwarded)
    } else {
        ImplicitTypeSource::Body
    };
    let reads = source.reads(&inference);
    let acyclic = tail.is_some() && reads.iter().all(|&f| implicit_return(db, f).acyclic);
    let recursive = !acyclic && reaches_self(db, func, reads);
    ImplicitReturn {
        ty: (!recursive).then(|| tail.unwrap_or_else(|| vlie_type_model::Type::new_error(db))),
        source,
        acyclic,
    }
}

/// A public inferred declaration type exposes the single declared
/// supertype of an anonymous object, while local and private non-inline
/// declarations preserve the anonymous object type itself.
fn inferred_declaration_type<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return ty;
    };
    if !file.language(db).is_kotlin() || func.inner_step(db).is_some() {
        return ty;
    }
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let declaration = func
        .property_item(db, tree)
        .map(|p| (p.visibility, p.modifiers))
        .or_else(|| {
            func.function_item(db, tree)
                .map(|f| (f.visibility, f.modifiers))
        });
    let Some((visibility, modifiers)) = declaration else {
        return ty;
    };
    if visibility == vlie_item_tree::Visibility::Private
        && !modifiers.contains(vlie_item_tree::Modifiers::INLINE)
    {
        return ty;
    }
    let view = vlie_declaration_index::ClassViewKey::of_file(db, func.file(db));
    vlie_inference_constraints_kotlin::approximate_declaration_type(db, view, ty)
}

fn is_property_body<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    if let Some(step) = func.inner_step(db) {
        return matches!(
            step.member,
            vlie_hir_queries::InnerMember::Property(_)
                | vlie_hir_queries::InnerMember::Accessor { .. }
        );
    }
    db.lookup_file(func.file(db)).is_some_and(|file| {
        func.property_item(db, vlie_item_tree::queries::item_tree(db, file))
            .is_some()
    })
}

/// Walk only branches that lack an acyclicity proof. The visited set is
/// local to this evaluation and never retained in a fixpoint memo. A view
/// of a common file calls the functions its declaring file names, so its own
/// function is found there.
fn reaches_self<'db>(db: &'db dyn Db, func: FunctionLoc<'db>, reads: &[FunctionLoc<'db>]) -> bool {
    let mut pending = reads.to_vec();
    let mut visited = rustc_hash::FxHashSet::default();
    let declared = func.declared(db);
    while let Some(callee) = pending.pop() {
        if callee == func || callee.declared(db) == declared {
            return true;
        }
        if visited.insert(callee) {
            let node = implicit_return(db, callee);
            if !node.acyclic {
                node.source.extend_reads(db, callee, &mut pending);
            }
        }
    }
    false
}

/// Whether the omitted Kotlin type supplied by `body` depends on a cycle.
/// This includes a body that reaches a cycle without being on it.
fn implicit_type_depends_on_cycle<'db>(db: &'db dyn Db, body: FunctionLoc<'db>) -> bool {
    if implicit_return(db, body).acyclic {
        return false;
    }
    let mut pending = vec![body];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(next) = pending.pop() {
        if !visited.insert(next) {
            continue;
        }
        let node = implicit_return(db, next);
        if node.acyclic {
            continue;
        }
        if node.ty.is_none() {
            return true;
        }
        node.source.extend_reads(db, next, &mut pending);
    }
    false
}

/// Whether the read at `range` sees a recursive implicit type or closes a
/// cycle while its own property's value is being typed. A property's value
/// can have a type of its own even when part of that value reads it recursively.
pub fn implicit_read_reports_cycle<'db>(
    db: &'db dyn Db,
    reader: FunctionLoc<'db>,
    range: rowan::TextRange,
    read: vlie_hir_queries::ImplicitReturnRead<'db>,
) -> bool {
    if implicit_type_depends_on_cycle(db, read.function) {
        return true;
    }
    // At this point any chain of forwarded types terminates. A property
    // value is also present in the enclosing class initialization body.
    let reader = reader.declared(db);
    let class_init = reader.inner_path(db).is_none()
        && reader.owner(db) == vlie_hir_queries::BodyOwner::ClassInit;
    if !class_init && !is_property_body(db, reader) {
        return false;
    }
    let mut next = Some(read.function);
    while let Some(body) = next {
        let ImplicitTypeSource::Property(forwarded) = implicit_return(db, body).source else {
            break;
        };
        let declared = body.declared(db);
        if declared == reader {
            return true;
        }
        if class_init
            && declared.inner_path(db).is_none()
            && matches!(declared.owner(db), vlie_hir_queries::BodyOwner::Member(_))
            && reader.file(db) == declared.file(db)
            && reader.item_loc(db) == declared.item_loc(db)
        {
            // These are the same class's initializer and its member
            // property value, which share a declaration anchor. Accessors
            // and properties of nested classes have their own anchors.
            let value = function_body(db, body);
            if value.body.body_expr.is_some_and(|expr| {
                value
                    .source_map
                    .expr_range_in_body(expr)
                    .contains_range(range)
            }) {
                return true;
            }
        }
        next = forwarded;
    }
    false
}

/// Infer the return type of a Kotlin expression-bodied function whose return type
/// is omitted (`fun f() = <expr>`), reading the body tail's inferred type.
///
/// This is the Kotlin **implicit return-type** model. A call to such a function
/// resolves its result type through here (see `member_type_from_index` and
/// `top_level_fn_return_type` in `walk::resolve`), and the calling body records
/// the read.
/// `None` means the type depends on itself (`fun f() = f()`, or a cycle through
/// other functions), which
/// [`RecursionInImplicitTypes`](vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes)
/// reports for every function on the cycle and at the calls that reach one. A
/// non-recursive function always has
/// `Some(ty)`, with `ty` falling back to `Error` when the body tail has no
/// recorded type.
pub fn fn_inferred_return_type<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<vlie_type_model::Type<'db>> {
    implicit_return(db, func).ty
}

/// The type of a Kotlin property inferred from the value or getter body at
/// `body`. A recursive implicit type has no result.
pub fn property_type_from_body<'db>(
    db: &'db dyn Db,
    body: FunctionLoc<'db>,
) -> Option<vlie_type_model::Type<'db>> {
    implicit_return(db, body).ty
}

/// The return type the body of the expression-bodied function at
/// `member_index` of the class at `loc` in `file` gives it, as `view` lists
/// the class's members: a Java reader reads a Kotlin function's inferred
/// type as the JVM type kotlinc writes for it, because the projection
/// writes no type the source leaves out (ADR-0679). The type names the
/// platform classes `view`'s compilation reads in place of another
/// compilation's declarations, as a written result does. `None` when no
/// type can be inferred, as for a recursive one.
pub fn inferred_member_return_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<vlie_type_model::Type<'db>> {
    let callee = declared_member_function(db, view, file, loc, member_index);
    let ty = fn_inferred_return_type(db, callee)?;
    Some(as_viewed(db, view, file, ty))
}

/// The body that types the member at `member_index` of the class at `loc`
/// in `file`, as `view` lists the class's members, when the member comes
/// from a property that writes no type: its value, or its getter's body.
/// A field, getter or setter the JVM view lists has that property's type.
pub(crate) fn omitted_property_body<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> Option<FunctionLoc<'db>> {
    let (loc, index) =
        vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
    let tree = vlie_declaration_index::declarations_in(db, view.declared(), file);
    let top_level = match tree.items.get(loc.top_level as usize) {
        Some(vlie_item_tree::Item::Property(property)) if loc.nesting.is_empty() => Some(property),
        _ => None,
    };
    let property = match top_level {
        Some(property) => property,
        None => match vlie_declaration_index::navigate_class_item(tree, &loc)?
            .members
            .get(index as usize)?
        {
            vlie_item_tree::MemberItem::Property(property) => property,
            _ => return None,
        },
    };
    if property.type_ref.is_some() {
        return None;
    }
    vlie_inference_receiver_lookup::property_declarations::typing_body(
        db, file, &loc, index, property,
    )
}

/// The type of the member at `member_index` of `owner`, a field or setter
/// parameter whose projected type `written` is unknown because its Kotlin
/// property writes none, as `view` reads it, with the property body that
/// gives it. `None` for any other member, and when no type can be inferred.
/// Every reader of a member's declared field or parameter types asks here
/// before it resolves or erases `written`.
pub(crate) fn omitted_member_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    member_index: u32,
    written: &vlie_item_tree::TypeRef,
) -> Option<(FunctionLoc<'db>, vlie_type_model::Type<'db>)> {
    if !matches!(written, vlie_item_tree::TypeRef::Error) {
        return None;
    }
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let tree = vlie_declaration_index::declarations_in(db, view, file);
    let loc = vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?;
    let body = omitted_property_body(db, view, file, &loc, member_index)?;
    let ty = fn_inferred_return_type(db, body)?;
    Some((body, as_viewed(db, view, file, ty)))
}

/// The function the member at `member_index` of the class at `loc` in
/// `file`, as `view` lists the class's members, is declared as.
pub(crate) fn declared_member_function<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    loc: &vlie_declaration_types::ItemLoc,
    member_index: u32,
) -> FunctionLoc<'db> {
    omitted_property_body(db, view, file, loc, member_index).unwrap_or_else(|| {
        let (loc, index) =
            vlie_declaration_index::declared_member_loc(db, view, file, loc, member_index);
        FunctionLoc::of_member(db, file.file_id(db), loc, index)
    })
}

/// The outermost type of `ty` as Java source names it: a Kotlin primitive or
/// mapped class is the JVM type kotlinc writes for it, so `kotlin.Int` is
/// `int`, or `java.lang.Integer` as a `reference` (a type argument or array
/// element). The types inside are the caller's to convert.
pub fn type_node_for_java_source<'db>(
    db: &'db dyn Db,
    ty: vlie_type_model::Type<'db>,
    reference: bool,
) -> vlie_type_model::Type<'db> {
    vlie_type_views::java_view::kotlin_node_for_java(db, ty, reference)
}

/// The outermost type of `ty` as source of the Kotlin file `from` names it: a
/// JVM primitive, array or mapped Java class is the Kotlin class that stands
/// for it, a mapped Java collection its mutable form. The types inside are
/// the caller's to convert.
pub fn type_node_for_kotlin_source<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from);
    vlie_type_views::kotlin_view::java_node_for_kotlin(db, view, ty)
}

/// `ty`, inferred for a function of `file`, as a reader through `view` sees
/// it: the JVM type kotlinc writes for a Kotlin function read from Java.
pub(crate) fn as_viewed<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    file: SourceFile,
    ty: vlie_type_model::Type<'db>,
) -> vlie_type_model::Type<'db> {
    let ty = if view.source_view() == vlie_declaration_index::SourceView::Jvm
        && file.language(db) != vlie_salsa::Language::Java
    {
        vlie_type_views::java_view::kotlin_type_for_java(db, ty)
    } else {
        ty
    };
    if file.language(db).is_kotlin() {
        // A Kotlin declaration can name a Java class explicitly, and an
        // inferred Kotlin type preserves that choice (Object(), for example).
        // Java signature projection belongs at the Java declaration boundary.
        vlie_type_views::platform_reading::canonicalize_identities_in_view(db, view, ty)
    } else {
        vlie_type_views::platform_reading::canonicalize_type_in_view(db, view, ty)
    }
}

/// Infer types for every expression in a function body.
///
/// Returns the grounded expression and resolution tables and settled
/// diagnostics. The first-stage queries provide types to the inference
/// graph, including members reading their enclosing bodies. The completing
/// query reads those results to settle Kotlin capture stability without
/// introducing a dependency from the first stage back to a member.
pub fn inference<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    if db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db))
    {
        return body_inference_with_facts(db, func).result;
    }
    let types = first_stage_inference(db, func);
    if needs_capture_completion(db, func, &types) {
        inference_complete(db, func)
    } else {
        types
    }
}

/// Navigation entry point for a generated column in the current body source map.
/// The originating schema is checked against current inference before its
/// anchor is used, so an obsolete identity cannot name a different column.
/// Like other external inference readers, this reads the completed result
/// through [`inference`].
pub fn schema_source_location<'db>(
    db: &'db dyn Db,
    mut member: vlie_hir_queries::MemberId<'db>,
) -> Option<(vlie_salsa::FileId, rowan::TextRange)> {
    use vlie_hir_queries::{ItemLoc, SchemaColumnSource};

    let mut visited = rustc_hash::FxHashSet::default();
    while visited.insert(member) {
        let vlie_salsa::DeclOrigin::Schema { location, columns } = member.owner.origin_ref(db)
        else {
            return None;
        };
        let column = (member.index / 2) as usize;
        columns.get(column)?;
        let function = FunctionLoc::new(
            db,
            location.file,
            location.top_level.map(|top_level| ItemLoc {
                top_level,
                nesting: location.nesting.clone(),
            }),
            location.owner,
            (!location.inner.is_empty()).then(|| location.inner.clone()),
        );
        let call = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(location.call));
        let inferred = inference(db, function);
        let sources = inferred.schema_sources(call)?;
        if sources.schema != member.owner {
            return None;
        }
        match *sources.columns.get(column)? {
            SchemaColumnSource::Expression(expr) => {
                let body = vlie_hir_queries::function_body(db, function);
                return Some((
                    location.file,
                    body.source_map
                        .expr_range_at(expr, vlie_hir_queries::body_base_offset(db, function)),
                ));
            }
            SchemaColumnSource::Column(original) => member = original,
        }
    }
    None
}

/// Run type inference for `func` and retain opt-in [`BodyLoweringFacts`] in
/// the same inference pass.
///
/// Reads converged [`fn_inferred_return_type`] and lexical-ancestor results
/// and never enters a Salsa cycle, so it is safely LRU-bounded. Default batch
/// `vlie check` never invokes this query and pays zero cost. Files that opt in
/// via `SourceFile::collect_lowering_facts` share this single query between
/// [`inference`] and [`body_lowering_facts`], inferring each body once.
// SAFETY: `unsafe(non_salsa_values)` is needed for the foreign
// `la_arena::Idx<T>` types (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`) in the
// result and lowering-facts maps and sets. Each index is a u32 with a phantom
// marker and holds no borrow; all remaining fields are owned data or
// Salsa-interned handles.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_inference_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceWithFacts<'db> {
    let opted_in = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    if opted_in && body_may_cycle(db, func) {
        let first = inference_cyclic_inner(db, func);
        if needs_capture_completion(db, func, &first.result) {
            let completed = inference_complete_inner(db, func);
            return BodyInferenceWithFacts {
                result: completed.result,
                facts: completed
                    .facts
                    .unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
            };
        }
        return BodyInferenceWithFacts {
            result: first.result,
            facts: first
                .facts
                .unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        };
    }
    let (result, facts) = infer_measured_with_facts(db, func, InferencePass::Types, true);
    if needs_capture_completion(db, func, &result) {
        let (completed, completed_facts) = complete_measured_with_facts(db, func, result, true);
        BodyInferenceWithFacts {
            result: completed,
            facts: completed_facts.unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        }
    } else {
        BodyInferenceWithFacts {
            result,
            facts: facts.unwrap_or_else(|| Arc::new(BodyLoweringFacts::empty())),
        }
    }
}

/// Opt-in per-body lowering facts for `func`, populated in the same inference
/// pass as [`inference`] without entering any Salsa cycle.
///
/// Default batch `vlie check` never calls this query. Callers that want both
/// [`InferenceResult`] and [`BodyLoweringFacts`] in one pass can either opt
/// the file in with `SourceFile::set_collect_lowering_facts` or call
/// [`body_inference_with_facts`] directly.
pub fn body_lowering_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyLoweringFacts<'db>> {
    body_inference_with_facts(db, func).facts
}

fn first_stage_inference<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    if body_may_cycle(db, func) {
        inference_cyclic(db, func)
    } else {
        inference_acyclic(db, func)
    }
}

fn needs_capture_completion<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: &InferenceResult<'db>,
) -> bool {
    if types.has_capture_candidates() {
        return true;
    }
    if func.inner_path(db).is_none()
        || db
            .lookup_file(func.file(db))
            .is_none_or(|file| !file.language(db).is_kotlin())
    {
        return false;
    }
    let mut inner = func;
    while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
        if first_stage_inference(db, site.owner).has_capture_candidates() {
            return true;
        }
        inner = site.owner;
    }
    false
}

/// Read a completed body from the inference graph. This is used for
/// lexical ancestors and for bodies supplying omitted Kotlin types, both
/// of which can be dependencies of a fixpoint.
pub(crate) fn completed_lexical_ancestor<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    let types = inference_cyclic(db, func);
    if needs_capture_completion(db, func, &types) {
        inference_complete(db, func)
    } else {
        types
    }
}

/// Complete Kotlin capture facts using the first-stage results. Omitted
/// types can call back into the inference graph, so completion can
/// participate in a Salsa cycle and its memo is never evicted.
// SAFETY: `unsafe(non_salsa_values)` is needed for the foreign
// `la_arena::Idx<T>` types (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`) in the
// result and optional lowering-facts maps and sets. Each index is a u32 with a
// phantom marker and holds no borrow. The remaining fields are owned data or
// Salsa-interned handles.
#[salsa::tracked(
    cycle_initial = infer_body_maybe_facts_cycle_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
fn inference_complete_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    let collect = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    // Route through `first_stage_inference` so cyclic bodies use LRU-free
    // `inference_cyclic` while non-cyclic bodies with captured mutable locals
    // reuse their LRU-bounded `inference_acyclic` memo without re-typing.
    let types = first_stage_inference(db, func);
    let (result, facts) = complete_measured_with_facts(db, func, types, collect);
    BodyInferenceMaybeFacts { result, facts }
}

fn inference_complete<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
    inference_complete_inner(db, func).result
}

/// Run type inference for a single function body without reading or storing
/// the body's Salsa inference memo.
///
/// Intended for benchmarking per-body inference latency (`REQ-3901`) after
/// prerequisite queries (item trees, declaration index, import maps, stubs,
/// supertypes, lowered bodies, and implicit return types of callees) have been
/// warmed on `db`. Always executes the full inference pass for `func` even
/// when `inference_acyclic` or `inference_cyclic` already holds a memo for it.
pub fn inference_uncached<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    let types = infer_measured(db, func, InferencePass::Types);
    if needs_capture_completion(db, func, &types) {
        complete_measured(db, func, types)
    } else {
        types
    }
}

/// Inference-dependent facts supplied to name resolution outside an active
/// inference walk: whether a Java `switch` statement is enhanced by its
/// selector's inferred type (JLS 14.11.2), read from [`inference`].
#[derive(Copy, Clone, Debug)]
pub struct InferredFacts;

impl<'db> vlie_name_resolution::ResolutionFacts<'db> for InferredFacts {
    fn switch_is_enhanced(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: vlie_hir_queries::ExprId<'db>,
    ) -> bool {
        vlie_inference_context::resolution_facts::switch_is_enhanced_in(
            db,
            func,
            switch,
            inference(db, func).as_ref(),
        )
    }
}

/// Whether the inference graph can reach `func`'s inference from inside
/// another inference: a body that declares an anonymous or local class, whose
/// members read the body's captured locals and whose anonymous supertypes the
/// body itself infers, or the Kotlin body that gives a function or property
/// with no declared type its own, which [`fn_inferred_return_type`] infers. A wrong answer costs a
/// second memo for one body, never a cycle panic.
pub fn body_may_cycle<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    let body = &function_body(db, func).body;
    if !body.anonymous_classes.is_empty() || !body.local_classes.is_empty() {
        return true;
    }
    let Some(file) = db.lookup_file(func.file(db)) else {
        return false;
    };
    if !file.language(db).is_kotlin() {
        return false;
    }
    // Kotlin member assignment types are dependencies of their enclosing
    // body's capture completion, which may be on an omitted-type cycle.
    if func.inner_path(db).is_some() {
        return true;
    }
    let tree = vlie_item_tree::queries::item_tree(db, file);
    if let Some(property) = func.property_item(db, tree) {
        let index = func.member(db).unwrap_or_default();
        return (property.stored_type_ref().is_none() || property.type_ref.is_none())
            && func.item_loc(db).is_some_and(|loc| {
                vlie_inference_receiver_lookup::property_declarations::typing_body(
                    db, file, loc, index, property,
                ) == Some(func)
            });
    }
    func.function_item(db, tree)
        .is_some_and(|f| f.return_type.is_none() && f.has_expression_body)
}

/// First-stage inference of a body no other body's first-stage inference
/// reaches, bounded by an LRU.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// the maps and sets of `InferenceResult` and its boxed `InferenceExtras`
// (`ExprId`, `PatId`, `BindingId`, each a `la_arena::Idx<T>`), a foreign type
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>`
// with no borrow. The values are interned handles (`Type`, `TypeId`,
// `FunctionLoc`), `DefId`s, each a value made of interned handles, indices
// and, for a local, a `BindingId`, and owned data such as a `Diagnostic`.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub(crate) fn inference_acyclic<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    infer_measured(db, func, InferencePass::Types)
}

/// First-stage inference of a body that may sit on a Salsa cycle, and the
/// entry point for dependencies inside the first-stage inference graph.
///
/// Cycle-safe via `cycle_initial`. A fixpoint query is never LRU-evicted: Salsa
/// can't tell its evicted memo from one a panicked cycle head left, and throws
/// `PropagatedPanic` where no query panicked (REQ-1065, BUG-0854).
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is the HIR ids that key
// the maps and sets of `InferenceResult`, its boxed `InferenceExtras`, and
// optional `BodyLoweringFacts` (`ExprId`, `PatId`, `BindingId`, `ScopeIdx`,
// each a `la_arena::Idx<T>`), a foreign type Salsa does not implement the trait
// for, which the orphan rule keeps this crate from doing. An `Idx<T>` is a
// `u32` plus a `PhantomData<fn() -> T>` with no borrow. The values are interned
// handles (`Type`, `TypeId`, `FunctionLoc`), `DefId`s, each a value made of
// interned handles, indices and, for a local, a `BindingId`, and owned data
// such as a `Diagnostic`.
#[salsa::tracked(
    cycle_initial = infer_body_maybe_facts_cycle_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
fn inference_cyclic_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> BodyInferenceMaybeFacts<'db> {
    let collect = db
        .lookup_file(func.file(db))
        .is_some_and(|sf| sf.collect_lowering_facts(db));
    let (result, facts) = infer_measured_with_facts(db, func, InferencePass::Types, collect);
    BodyInferenceMaybeFacts { result, facts }
}

pub(crate) fn inference_cyclic<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Arc<InferenceResult<'db>> {
    inference_cyclic_inner(db, func).result
}

/// The inputs of an inference walk. Validation supplies completed capture
/// information for lexical ancestors directly, without querying their
/// completing inference.
#[derive(Copy, Clone)]
enum InferencePass<'a, 'db> {
    Types,
    Complete(&'a Arc<InferenceResult<'db>>),
    CaptureCycle {
        lexical: &'a Arc<InferenceResult<'db>>,
        states: &'a [vlie_inference_context::refinements::CaptureValueSnapshot<'db>],
    },
    Validate {
        types: &'a Arc<InferenceResult<'db>>,
        ancestors: &'a rustc_hash::FxHashMap<
            FunctionLoc<'db>,
            vlie_inference_context::context::LexicalEnvironment<'db>,
        >,
    },
}

fn infer_measured<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
) -> Arc<InferenceResult<'db>> {
    infer_measured_with_facts(db, func, pass, false).0
}

fn infer_measured_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    let _stage = func.stage_span(db, "inference", "infer_measured");
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Inference, || {
        vlie_runtime::phase_spans::phase_span(AnalysisPhase::Inference, || {
            vlie_inference_interface::counters::record_body_inferred();
            if record_lowering_facts {
                vlie_inference_interface::counters::record_lowering_facts_body();
            }
            inference_inner(db, func, pass, record_lowering_facts)
        })
    })
}

/// The Java diagnostics body inference reports. Each one's check inspects the
/// whole body, so inference counts it once per body it infers (REQ-3916).
const JAVA_CODES: &[vlie_diagnostics::DiagnosticKind] = {
    use vlie_diagnostics::DiagnosticKind as K;
    &[
        K::AbstractMemberAccessedDirectly,
        K::AssignmentToFinal,
        K::CaseConstantIncompatibleWithSelector,
        K::DuplicateCaseLabel,
        K::DuplicateUnconditionalPattern,
        K::EnumCaseLabelNotConstant,
        K::FalseConstantGuard,
        K::GuardAssignsOuterVariable,
        K::MethodReferenceThrowsIncompatible,
        K::MultiCatchAlternativesRelated,
        K::TryResourceAssignment,
        K::NonConstantCaseLabel,
        K::PatternDominated,
        K::PatternOrEnumConstantRequired,
        K::QualifiedEnumCaseLabel,
        K::UnconditionalPatternAndDefault,
        K::DefaultAndBothBooleanValues,
        K::UnconditionalPatternAndBothBooleanValues,
        K::RedundantSuperInterfaceQualifier,
        K::OverriddenDefaultSuperCall,
        K::StaticInterfaceMethodThroughInstance,
        K::ReferenceTypeRequired,
        K::AbstractTypeInstantiation,
        K::AmbiguousMethodInvocation,
        K::AmbiguousReference,
        K::ArgumentTypeMismatch,
        K::ArrayRequired,
        K::CannotDereference,
        K::CannotInferLocalVariableType,
        K::PatternTypeCannotInfer,
        K::DiamondInferenceFailure,
        K::ExceptionNeverThrownInTry,
        K::InaccessibleEnclosingType,
        K::InaccessibleMember,
        K::InaccessibleType,
        K::IncomparableTypes,
        K::IllegalInitializerForType,
        K::ForeachNotApplicable,
        K::ResourceNotAutoCloseable,
        K::DeconstructionPatternOnlyRecords,
        K::DeconstructionPatternVarNotAllowed,
        K::IncorrectNumberOfNestedPatterns,
        K::InstanceofReifiableNotSafe,
        K::LambdaBodyNotStatementExpression,
        K::ExplicitTypeArgumentsOutsideBounds,
        K::IncompatibleInferenceBounds,
        K::InconvertibleCast,
        K::InferenceArgLengthMismatch,
        K::WrongNumberOfMethodTypeArguments,
        K::InferredTypeViolatesBounds,
        K::InvalidArgumentCount,
        K::MethodReferenceNotApplicable,
        K::MethodReferenceAmbiguous,
        K::BoundMethodReferenceToStatic,
        K::MethodReferenceInaccessible,
        K::MethodReferenceArityMismatch,
        K::LambdaReturnNotConvertible,
        K::LambdaReturnLossyConversion,
        K::LambdaReturnsValueForVoid,
        K::LambdaMissingReturnValue,
        K::LambdaConditionalBodyForVoid,
        K::LambdaBodyNeitherValueNorVoidCompatible,
        K::NotAFunctionalInterface,
        K::FunctionalInterfaceWithoutAbstractMethod,
        K::FunctionalInterfaceWithSeveralAbstractMethods,
        K::IncompatibleFunctionDescriptors,
        K::GenericLambdaTarget,
        K::IntersectionTargetComponentNotInterface,
        K::LambdaParameterTypesMismatch,
        K::MethodReferenceReturnIncompatible,
        K::MethodReferenceNoSuchMethod,
        K::RawConstructorReferenceWithTypeArguments,
        K::StaticMethodReferenceThroughParameterizedType,
        K::NoFunctionalInterfaceInstance,
        K::LossyConversion,
        K::MissingReturnValue,
        K::NoApplicableOverload,
        K::NonStaticReferenceFromStaticContext,
        K::NotAnEnclosingClass,
        K::OperatorNotApplicable,
        K::TypeMismatch,
        K::UnexpectedReturnValue,
        K::UnexpectedType,
        K::JPatternExpected,
        K::JIllegalParenthesizedExpression,
        K::UnreportedCheckedException,
        K::UnreportedExceptionDefaultConstructor,
        K::UnreportedExceptionImplicitClose,
        K::TryResourceCloseMayBeInterrupted,
        K::UnresolvedField,
        K::UnresolvedMethod,
        K::UnresolvedName,
        K::UnresolvedQualifierSegment,
        K::UnresolvedTypeRef,
        K::SourceFileWithoutClass,
        K::VarargsArgumentMismatch,
        K::InaccessibleVarargsType,
        K::AnonymousClassConstructorNotFound,
        K::ValueBasedWhereIdentityExpected,
    ]
};

/// The Kotlin diagnostics body inference reports, counted as [`JAVA_CODES`]
/// are.
const KOTLIN_CODES: &[vlie_diagnostics::DiagnosticKind] = {
    use vlie_diagnostics::DiagnosticKind as K;
    &[
        K::KAbstractClassInstantiated,
        K::KAbstractMemberAccessedDirectly,
        K::KAmbiguousContextArgument,
        K::KArgumentPassedTwice,
        K::KBuilderInferenceAnonymousType,
        K::KBuilderInferenceMultiLambdaRestriction,
        K::KBuilderInferenceStubReceiverEscapes,
        K::KCallableReferenceLhsNotAClass,
        K::KCannotInferParameterType,
        K::KCapturedVariableSmartcastImpossible,
        K::KComponentFunctionOnNullable,
        K::KContextSensitiveResolutionAmbiguity,
        K::KConventionCallAmbiguity,
        K::KCrossModulePropertySmartcastImpossible,
        K::KCustomGetterSmartcastImpossible,
        K::KDelegateOperatorMissing,
        K::KDelegateOperatorNoneApplicable,
        K::KDelegateOperatorReturnTypeMismatch,
        K::KDelegatedPropertyMemberOperatorMissing,
        K::KDelegatedPropertyMemberOperatorNoneApplicable,
        K::KDelegatedPropertyMemberOperatorReturnTypeMismatch,
        K::KDelegatedPropertySmartcastImpossible,
        K::KFunctionExpected,
        K::KImplicitNothingType,
        K::KInaccessibleType,
        K::KInapplicableCandidate,
        K::KIncompatibleEnumComparison,
        K::KIncompatibleInferenceBounds,
        K::KInferredTypeViolatesBounds,
        K::KInvalidArgumentCount,
        K::KInvisibleReference,
        K::KInvisibleSetter,
        K::KIteratorOnNullable,
        K::KMixingNamedAndPositionalArguments,
        K::KMutablePropertySmartcastImpossible,
        K::KNamedArgumentsNotAllowed,
        K::KNestedClassViaInstance,
        K::KNoCompanionObject,
        K::KNoInformationForTypeParameter,
        K::KNonVarargSpread,
        K::KNullForNonNullType,
        K::KNullabilityMismatch,
        K::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
        K::KObjectOrInterfaceInstantiated,
        K::KOpenPropertySmartcastImpossible,
        K::KOverloadResolutionAmbiguity,
        K::KPlatformTypeCoercion,
        K::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
        K::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
        K::KRecursionInImplicitTypes,
        K::KRecursionInInline,
        K::KResolutionToClassifier,
        K::KSealedClassInstantiated,
        K::KSmartcastImpossibleOnImplicitInvokeReceiver,
        K::KSpreadOfNullableArray,
        K::KThrowableTypeMismatch,
        K::KTypeMismatch,
        K::KTypeMismatchBasedOnJavaAnnotations,
        K::KTypeMismatchWhenFlexibilityChanges,
        K::KTypeParameterNotAValue,
        K::KUnexpectedSafeCall,
        K::KUnknownNamedArgument,
        K::KUnresolvedReference,
        K::KUnresolvedReferenceWrongReceiver,
        K::KUnsafeCall,
        K::KUnsafeCallableReference,
        K::KUnsafeImplicitInvokeCall,
        K::KUnsafeInfixCall,
        K::KUnsafeOperatorCall,
        K::KValReassignment,
        K::KVarargOutsideParentheses,
        K::KVariableExpected,
    ]
};

/// Complete a body and validate its member values against the lexical
/// types and facts that the completed walk actually establishes. A local
/// copy inferred in the enclosing body can itself have a different type
/// once a provisional capture fact is invalidated.
fn complete_measured<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: Arc<InferenceResult<'db>>,
) -> Arc<InferenceResult<'db>> {
    complete_measured_with_facts(db, func, types, false).0
}

/// Hard cap on Kotlin capture-completion and member-write revalidation
/// iterations, preventing unbounded growth if an erroneous generic body
/// synthesizes strictly deeper types on every pass.
const MAX_CAPTURE_ITERATIONS: usize = 32;

fn complete_measured_with_facts<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: Arc<InferenceResult<'db>>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    let bwsm = function_body(db, func);
    let has_members = types.has_capture_candidates()
        && (!bwsm.body.anonymous_classes.is_empty() || !bwsm.body.local_classes.is_empty());
    let mut lexical = types;
    let mut completed_seen: Vec<Arc<InferenceResult<'db>>> = Vec::new();
    let mut iterations = 0usize;
    let (result, facts) = loop {
        salsa::Database::unwind_if_revision_cancelled(db);
        let (result, facts) = infer_measured_with_facts(
            db,
            func,
            InferencePass::Complete(&lexical),
            record_lowering_facts,
        );
        if !has_members || lexical.same_capture_environment(&result) {
            break (result, facts);
        }
        iterations += 1;
        if let Some(at) = completed_seen
            .iter()
            .position(|old| old.same_capture_environment(&result))
        {
            // Include `lexical` (the last state before repeating `completed_seen[at]`)
            // so a 2-cycle `S1 -> S2 -> S1` compares both states of the cycle
            // and never compares against the empty first-stage `types`.
            let states: Vec<_> = completed_seen[at..]
                .iter()
                .chain(std::iter::once(&lexical))
                .map(|old| old.capture_value_types().to_vec().into_boxed_slice())
                .collect();
            break infer_measured_with_facts(
                db,
                func,
                InferencePass::CaptureCycle {
                    lexical: &result,
                    states: &states,
                },
                record_lowering_facts,
            );
        }
        if iterations >= MAX_CAPTURE_ITERATIONS {
            let states: Vec<_> = completed_seen
                .iter()
                .chain(std::iter::once(&lexical))
                .map(|old| old.capture_value_types().to_vec().into_boxed_slice())
                .collect();
            break infer_measured_with_facts(
                db,
                func,
                InferencePass::CaptureCycle {
                    lexical: &result,
                    states: &states,
                },
                record_lowering_facts,
            );
        }
        if iterations > 1 {
            completed_seen.push(lexical);
        }
        lexical = result;
    };
    if let Some(file) = db.lookup_file(func.file(db)) {
        let codes = match file.language(db) {
            vlie_core::Language::Java => JAVA_CODES,
            _ => KOTLIN_CODES,
        };
        vlie_runtime::counters::record_stage(codes, 1);
    }
    (result, facts)
}

fn inference_inner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    pass: InferencePass<'_, 'db>,
    record_lowering_facts: bool,
) -> (
    Arc<InferenceResult<'db>>,
    Option<Arc<BodyLoweringFacts<'db>>>,
) {
    // Get SourceFile — functions in missing files produce an empty result.
    let Some(sf) = db.lookup_file(func.file(db)) else {
        let facts = record_lowering_facts.then(|| Arc::new(BodyLoweringFacts::empty()));
        return (Arc::new(InferenceResult::empty()), facts);
    };
    let codes = match sf.language(db) {
        vlie_core::Language::Java => JAVA_CODES,
        _ => KOTLIN_CODES,
    };
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);

    let mut ctx = InferenceContext::new(db, func, bwsm, fim);
    ctx.record_lowering_facts = record_lowering_facts;
    match pass {
        InferencePass::Types => {}
        InferencePass::Complete(types) => {
            ctx.stage = InferenceStage::Complete;
            ctx.captured_mutable_locals.load_types(db, func, types);
            validate_member_writes(db, func, types, &mut ctx.captured_mutable_locals);
        }
        InferencePass::CaptureCycle { lexical, states } => {
            ctx.stage = InferenceStage::Complete;
            ctx.captured_mutable_locals.load_snapshot(lexical);
            ctx.captured_mutable_locals
                .invalidate_cyclic_members(states);
        }
        InferencePass::Validate { types, ancestors } => {
            ctx.stage = InferenceStage::Validate;
            let mut inner = func;
            while let Some(site) = vlie_name_resolution::capture_site(db, inner) {
                if let Some(environment) = ancestors.get(&site.owner) {
                    ctx.enclosing_overrides
                        .insert(site.owner, environment.clone());
                }
                inner = site.owner;
            }
            ctx.captured_mutable_locals.load_types(db, func, types);
        }
    }
    crate::entry::walk_body(&mut ctx);
    // Only the walk that supplies the published diagnostics counts a check.
    if ctx.stage == InferenceStage::Types
        && ctx.captured_mutable_locals.is_empty()
        && !ctx.enclosing_has_captures
    {
        vlie_runtime::counters::record_stage(codes, 1);
    }
    check_walked_body(&mut ctx);
    // Avoid building and retaining discarded lowering facts on a first-stage
    // pass that will be superseded by capture completion.
    if ctx.stage == InferenceStage::Types
        && (!ctx.captured_mutable_locals.is_empty() || ctx.enclosing_has_captures)
    {
        ctx.record_lowering_facts = false;
    }
    let kotlin = sf.language(db).is_kotlin();
    let captured_subjects = if kotlin {
        vlie_inference_candidate_mapping::captured_type::captured_subjects(&ctx)
    } else {
        Vec::new()
    };
    let view = ctx.view;
    let file_id = ctx.file;
    let bwsm_for_match = Arc::clone(&ctx.bwsm);
    let (result, facts) = ctx.fixup_with_lowering_facts(
        captured_subjects,
        vlie_inference_type_attribution::lambda_values::discarded_lambda_values,
        vlie_inference_lowering_facts::extract_lowering_facts,
    );
    let result = if kotlin {
        let coverage = vlie_inference_branch_coverage::flow_match::kotlin_when_coverage(
            db,
            file_id,
            &bwsm_for_match,
            &result,
        );
        result.with_match_flow(coverage, Vec::new())
    } else {
        let switches = vlie_inference_branch_coverage::flow_match::expected_exhaustive_switches(
            db,
            view,
            &bwsm_for_match.body,
            &result,
        );
        result.with_match_flow(Vec::new(), switches)
    };
    (Arc::new(result), facts.map(Arc::new))
}

/// The checks that read the types and resolutions of a whole walked body.
fn check_walked_body(ctx: &mut InferenceContext<'_>) {
    // Post-pass: checked-exception flow (J23001 / J23003), which needs the
    // completed call resolutions and expression types the walk produced.
    vlie_inference_diagnostics::check_exceptions(ctx);
    // Post-pass: type-name-as-value misuse (J08006), which needs the completed
    // path resolutions.
    vlie_inference_diagnostics::check_unexpected_type(ctx);
    // Post-pass: uses of a deprecated member or type (J30001, J30002), which
    // needs the completed call, field, constructor and path resolutions.
    vlie_inference_diagnostics::check_deprecated_uses(ctx);
    // Post-pass: members a serializable lambda or class uses that
    // deserialization may not reach (J31015, J31016), which needs the
    // completed resolutions and the lambdas' target types.
    vlie_inference_diagnostics::check_serializable_access(ctx);
    // Post-pass: a value-based class where identity is expected through an
    // inferred type or an argument (J32006), which needs the completed
    // types and resolutions.
    vlie_inference_diagnostics::check_requires_identity(ctx);
    // Post-pass: the off-by-default lint warnings that read the body's
    // types and resolutions (J07007, J08012, J29002).
    vlie_inference_diagnostics::check_lints(ctx);
    // Post-pass: the Java rules on a switch's labels together (J22004,
    // J22006 to J22008), which need every label typed.
    vlie_inference_diagnostics::check_switch_labels(ctx);
    // Post-pass: assignments to a Java `final` field outside the code that
    // may initialize it (J21006), which need the targets' resolutions.
    vlie_inference_diagnostics::check_final_field_assignments(ctx);
    // Post-pass: a guard's assignments to variables it doesn't declare
    // (J21008), which need the targets' resolutions.
    vlie_inference_diagnostics::check_guard_assignments(ctx);
    // Post-pass: a Kotlin name read through an implicit receiver that a DSL
    // marker hides (K06004), which needs the receivers of the function
    // literals and the completed call and path resolutions.
    vlie_inference_diagnostics::check_dsl_scopes(ctx);
    // Post-pass: the expressions that read omitted function or property
    // types, which K10001 reports at when the read reaches a cycle.
    vlie_inference_diagnostics::record_implicit_return_calls(ctx);
}

/// Revalidate member assignment values with the declaring body's typed
/// capture relation. Member reads use the same resolution-order test as
/// reads in lambdas. The lexical environments are supplied explicitly,
/// so no member walks back into the completing query of this body.
fn validate_member_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    types: &Arc<InferenceResult<'db>>,
    captures: &mut vlie_inference_context::refinements::CapturedLocals<'db>,
) {
    use rustc_hash::FxHashMap;
    use vlie_inference_context::context::LexicalEnvironment;

    let members = captures.writing_members(db);
    if members.is_empty() {
        return;
    }
    // Fetch first-stage inference and nested-class presence once per member
    // instead of repeating them on every revalidation iteration.
    let member_inputs: Vec<_> = members
        .iter()
        .map(|&member| {
            let raw = first_stage_inference(db, member);
            let bwsm = function_body(db, member);
            let has_inner =
                !bwsm.body.anonymous_classes.is_empty() || !bwsm.body.local_classes.is_empty();
            (member, raw, has_inner)
        })
        .collect();
    let mut ancestors = FxHashMap::default();
    let mut seen = FxHashMap::default();
    let mut states = Vec::new();
    // A write can change the type of a later write that reads the narrowed
    // local. Later writes cannot make earlier values stable: their types are
    // unresolved at those reads. Repeat until the ordered value relation
    // settles, with a cycle guard and iteration cap for erroneous recursive
    // type dependencies.
    loop {
        let state = captures.value_types();
        if let Some(&at) = seen.get(&state) {
            captures.invalidate_cyclic_members(&states[at..]);
            break;
        }
        if states.len() >= MAX_CAPTURE_ITERATIONS {
            captures.invalidate_cyclic_members(&states);
            break;
        }
        seen.insert(state.clone(), states.len());
        states.push(state);
        salsa::Database::unwind_if_revision_cancelled(db);
        let mut changed = false;
        ancestors.clear();
        // Transfer the relation to the environment. A member shares it
        // during its walk and releases it before the next member begins.
        ancestors.insert(
            func,
            LexicalEnvironment {
                result: types.clone(),
                captures: Arc::new(std::mem::take(captures)),
            },
        );
        for (member, raw, has_inner) in &member_inputs {
            let result = infer_measured(
                db,
                *member,
                InferencePass::Validate {
                    types: raw,
                    ancestors: &ancestors,
                },
            );
            if let Some(environment) = ancestors.get_mut(&func) {
                let relation = Arc::make_mut(&mut environment.captures);
                changed |= relation.update_member_types(*member, &result);
            }
            if *has_inner {
                let bwsm = function_body(db, *member);
                let mut member_captures =
                    vlie_inference_context::refinements::compute_captured_mutated_locals(
                        db, *member, &bwsm,
                    );
                member_captures.load_snapshot(&result);
                ancestors.insert(
                    *member,
                    LexicalEnvironment {
                        result,
                        captures: Arc::new(member_captures),
                    },
                );
            }
        }
        if let Some(environment) = ancestors.remove(&func) {
            *captures = Arc::unwrap_or_clone(environment.captures);
        }
        if !changed {
            break;
        }
    }
}

/// File-level type-inference diagnostics (`Jxxxxx`/`Kxxxxx`), surfaced for
/// aggregation by `all_diagnostics`.
///
/// Inference runs per function body and records diagnostics into
/// [`InferenceResult::diagnostics`]; this query enumerates the file's functions
/// (see [`vlie_hir_queries::file_functions`]) and concatenates their inference
/// diagnostics into one file-level stream.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn type_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Inference);
    let mut out = Vec::new();
    out.extend(implicit_return_type_diagnostics(db, file));
    out.extend(type_parameter_misuse_diagnostics(db, file));
    for func in file_functions(db, file) {
        out.extend(
            inference(db, func).diagnostics_at(vlie_hir_queries::body_base_offset(db, func)),
        );
    }
    // A Java field initializer is checked against the field's type like any
    // assignment (JLS 8.3.2), so it is inferred for its diagnostics too.
    for func in vlie_hir_queries::file_field_initializers(db, file) {
        out.extend(
            inference(db, func).diagnostics_at(vlie_hir_queries::body_base_offset(db, func)),
        );
    }
    // J06007 for a type a signature of a Java local or anonymous class
    // names, which no class path of the semantic validator reaches.
    out.extend(
        vlie_type_hierarchy::java_body_class_signature::java_body_class_signature_diagnostics(
            db, file,
        ),
    );
    Arc::from(out)
}

/// K09016 — a type parameter referenced as a value/expression (a bare name
/// used as an argument, receiver, or standalone expression, or on the
/// left-hand side of `.`), where only a value is permitted.
///
/// A model by-product of the Kotlin lowering + scope tree, not the full
/// expression-type inference walk: every single-segment `Expr::Path` in a
/// function body is checked against the enclosing function's and (if it is a
/// method) enclosing class's own type-parameter names, but only when
/// the name reaches nothing else: a type parameter is no candidate in an
/// expression, so a local, a property of the companion object, a class or,
/// before a dot, a package of its name is what the expression reads.
fn type_parameter_misuse_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::Expr;
    use vlie_item_tree::Modifiers;
    use vlie_item_tree::queries::item_tree;

    if !file.language(db).is_kotlin() {
        return Vec::new();
    }

    let tree = item_tree(db, file);
    let fim = std::cell::OnceCell::new();
    let mut out = Vec::new();

    for func in file_functions(db, file) {
        let Some(item_loc) = func.item_loc(db) else {
            continue;
        };
        let mut names: Vec<&str> = Vec::new();
        // The class's own type parameters, plus enclosing classes' type
        // parameters while walking out through `inner` classes.
        let mut current_loc = Some(item_loc.clone());
        while let Some(loc) = current_loc {
            let Some(cls) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
                break;
            };
            names.extend(cls.type_params.iter().map(|tp| tp.name.as_str()));
            if !cls.modifiers.contains(Modifiers::INNER) || loc.nesting.is_empty() {
                break;
            }
            current_loc = Some(vlie_declaration_types::ItemLoc {
                top_level: loc.top_level,
                nesting: loc.nesting[..loc.nesting.len() - 1].into(),
            });
        }
        // A property accessor's are the property's.
        let own = func
            .function_item(db, tree)
            .map(|f| &f.type_params)
            .or_else(|| func.property_item(db, tree).map(|p| &p.type_params));
        let own = own.map_or(&[][..], |params| &params[..]);
        names.extend(own.iter().map(|tp| tp.name.as_str()));
        if names.is_empty() {
            continue;
        }
        let has_reified = own.iter().any(|tp| tp.is_reified);
        let is_reified = |name: &str| {
            has_reified
                && own
                    .iter()
                    .any(|tp| tp.is_reified && tp.name.as_str() == name)
        };

        let bwsm = function_body(db, func);
        // `T::class` names a reified type parameter as the class it is.
        let class_references: rustc_hash::FxHashSet<_> = if has_reified {
            bwsm.body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    Expr::ClassRef(vlie_hir_queries::ClassRefTarget::Expr(of)) => Some(*of),
                    _ => None,
                })
                .collect()
        } else {
            rustc_hash::FxHashSet::default()
        };
        let base_offset = std::cell::OnceCell::new();
        for (expr_id, expr) in bwsm.body.exprs.iter() {
            let Expr::Path(p) = expr else { continue };
            let [seg] = p.segments.as_ref() else { continue };
            if !names.contains(&seg.as_str())
                || (is_reified(seg.as_str()) && class_references.contains(&expr_id))
            {
                continue;
            }
            let scope = bwsm.scopes.expr_scopes.get(&expr_id);
            let import_map = fim.get_or_init(|| file_import_map(db, file));
            let values = vlie_name_resolution::resolve_kotlin_variable_in_body(
                db,
                import_map,
                func,
                &bwsm,
                scope.copied().unwrap_or(bwsm.scopes.root),
                seg,
                &InferredFacts,
            );
            if !values.is_empty()
                || heads_package_path(db, func, expr_id, seg)
                || inference(db, func).named_type(expr_id).is_some()
            {
                continue;
            }
            let base = *base_offset.get_or_init(|| vlie_hir_queries::body_base_offset(db, func));
            let Some(range) = bwsm
                .source_map
                .expr_source(expr_id)
                .and_then(|p| p.as_ref())
                .map(|p| p.file_range(base))
            else {
                continue;
            };
            out.push(Diagnostic::with_args(
                DiagnosticKind::KTypeParameterNotAValue,
                range,
                [seg.clone()],
            ));
        }
    }

    out
}

/// Whether the Kotlin name `head`, read at `expr_id` in `func`, stands before
/// a dot and names a package.
fn heads_package_path<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr_id: vlie_hir_queries::ExprId<'db>,
    head: &str,
) -> bool {
    vlie_hir_queries::body_sites(db, func)
        .kotlin()
        .dotted_names_in_body(&expr_id)
        .is_some_and(|names| names.len() > 1)
        && vlie_declaration_index::package_exists(db, vlie_core::Language::Kotlin, head)
}

/// Definition-site diagnostics for Kotlin implicit (undeclared) return types:
/// `K10001`
/// [`RecursionInImplicitTypes`](vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes)
/// when the implicit type depends on itself ([`fn_inferred_return_type`] is
/// `None`), and `K10002`
/// [`ImplicitNothingType`](vlie_diagnostics::DiagnosticKind::KImplicitNothingType) when
/// the inferred tail type is `Nothing` (`TypeKind::Never`), e.g. a `throw` body.
///
/// The declaration reports are emitted once per function, at its body range.
/// Only Kotlin expression-bodied functions with no declared return type qualify
/// for them; a declared return type is treated as explicit intent and suppresses
/// both. K10001 also reports at the calls that reach a cycle, in any Kotlin body,
/// one with a declared return type included ([`poisoned_call_diagnostics`]).
fn implicit_return_type_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_item_tree::queries::item_tree;

    if !file.language(db).is_kotlin() {
        return Vec::new();
    }

    let tree = item_tree(db, file);
    let mut out = Vec::new();
    // The body's range is file-local position data the item tree doesn't
    // hold, read from the parse only once a diagnostic reports.
    let declarations = std::cell::OnceCell::new();
    // A function of an object expression or local class is no item-tree
    // declaration, so its own node holds its body.
    let body_range = |func: FunctionLoc<'_>, ast_id: vlie_item_tree::FileAstId| {
        if func.inner_step(db).is_some() {
            return vlie_hir_queries::function_declaration_node(db, func)
                .and_then(|node| vlie_item_tree::decl_syntax::kt_expression_body_range(&node));
        }
        let declarations = declarations.get_or_init(|| {
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            vlie_item_tree::declaration_nodes(&root, file.language(db))
        });
        declarations
            .get(ast_id.0 as usize)
            .and_then(vlie_item_tree::decl_syntax::kt_expression_body_range)
    };

    for func in file_functions(db, file) {
        let Some(fun_item) = func.declaration(db, tree) else {
            continue;
        };

        // Only Kotlin expression bodies with an omitted return type participate.
        if fun_item.return_type.is_some() || !fun_item.has_expression_body {
            continue;
        }

        match fn_inferred_return_type(db, func) {
            // The implicit type depends on itself.
            None => {
                if let Some(range) = body_range(func, fun_item.ast_id) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KRecursionInImplicitTypes,
                        range,
                        [smol_str::SmolStr::new(fun_item.name.as_str())],
                    ));
                }
            }
            // An override's return type is the overridden function's, which
            // its `throw` body need not spell.
            Some(ty)
                if ty.is_nothing(db)
                    && !fun_item
                        .modifiers
                        .contains(vlie_item_tree::Modifiers::OVERRIDE) =>
            {
                if let Some(range) = body_range(func, fun_item.ast_id) {
                    out.push(Diagnostic::new(DiagnosticKind::KImplicitNothingType, range));
                }
            }
            Some(_) => {}
        }
    }
    out.extend(poisoned_call_diagnostics(db, file));
    out
}

/// K10001 at each expression of a Kotlin body typed by a function whose
/// omitted return type depends on a cycle (kotlinc's
/// `RECURSION_IN_IMPLICIT_TYPES` where the poisoned type is read), in every
/// body that runs code: a function's, an initializer's, a default value's and
/// an accessor's. A body whose own implicit return type is recursive reports
/// at its declaration alone.
fn poisoned_call_diagnostics(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    for func in file_functions(db, file) {
        let calls = inference(db, func);
        let mut calls = calls.implicit_return_calls().peekable();
        if calls.peek().is_none() {
            continue;
        }
        let on_cycle = func
            .declaration(db, tree)
            .is_some_and(|item| item.return_type.is_none() && item.has_expression_body)
            && fn_inferred_return_type(db, func).is_none();
        if on_cycle {
            continue;
        }
        let bwsm = function_body(db, func);
        let first = out.len();
        let mut named = rustc_hash::FxHashMap::default();
        let mut poisoned = rustc_hash::FxHashMap::default();
        for (call, read) in calls {
            let callee = read.function;
            let range = bwsm.source_map.expr_range_in_body(call);
            if !implicit_read_reports_cycle(db, func, range, read) {
                continue;
            }
            // A call names the function it calls, a local one included.
            let name = match &bwsm.body.exprs[call] {
                vlie_hir_queries::Expr::Call { method_name, .. } => Some(method_name.clone()),
                _ => implicit_declaration_name(db, callee),
            };
            if let Some(name) = &name {
                named.insert(call, name.clone());
            }
            if let Some(name) = name
                && !range.is_empty()
            {
                out.push(Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
                    range,
                    [name.clone()],
                ));
                if !read.smart_cast {
                    poisoned.insert(call, name);
                }
            }
        }
        out.extend(poisoned_block_diagnostics(&bwsm, &poisoned));
        out.extend(poisoned_condition_diagnostics(&bwsm, &named));
        let base = vlie_hir_queries::body_base_offset(db, func);
        for diagnostic in &mut out[first..] {
            *diagnostic = vlie_hir_queries::diagnostic_at(diagnostic.clone(), base);
        }
    }
    out
}

/// K10001 at the `{` of each block whose value is an expression in
/// `poisoned`, as kotlinc reports the block's type. A smart cast gives the
/// value a type of its own, so such a read isn't in `poisoned`. A lambda
/// literal's body records no brace.
fn poisoned_block_diagnostics<'db>(
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    poisoned: &rustc_hash::FxHashMap<vlie_hir_queries::ExprId<'db>, smol_str::SmolStr>,
) -> Vec<Diagnostic> {
    if poisoned.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (block, _) in bwsm.body.exprs.iter() {
        let Some(name) = vlie_inference_diagnostics::block_value(&bwsm.body, block)
            .and_then(|value| poisoned.get(&value))
        else {
            continue;
        };
        let Some(&start) = bwsm.source_map.block_brace_in_body(&block) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
            rowan::TextRange::at(start, rowan::TextSize::new(1)),
            [name.clone()],
        ));
    }
    out
}

/// K10001 at each condition of a `when` whose subject is in `poisoned`: a
/// condition tests the subject, so kotlinc reads its type there too. A
/// condition that is in `poisoned` itself has its report.
fn poisoned_condition_diagnostics<'db>(
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    poisoned: &rustc_hash::FxHashMap<vlie_hir_queries::ExprId<'db>, smol_str::SmolStr>,
) -> Vec<Diagnostic> {
    use vlie_hir_queries::{Expr, Pat};
    if poisoned.is_empty() {
        return Vec::new();
    }
    let body = &bwsm.body;
    let mut out = Vec::new();
    for (_, expr) in body.exprs.iter() {
        let Expr::Match {
            scrutinee, arms, ..
        } = expr
        else {
            continue;
        };
        let Some(name) = poisoned.get(scrutinee) else {
            continue;
        };
        for arm in arms {
            let conditions = match &body.pats[arm.pat] {
                Pat::Or(conditions) => &conditions[..],
                _ => std::slice::from_ref(&arm.pat),
            };
            for &condition in conditions {
                if matches!(&body.pats[condition], Pat::Literal(e) if poisoned.contains_key(e)) {
                    continue;
                }
                let range = bwsm.source_map.pat_range_in_body(condition);
                if !range.is_empty() {
                    out.push(Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes,
                        range,
                        [name.clone()],
                    ));
                }
            }
        }
    }
    out
}

/// The name of the declaration whose body at `func` gives it its type.
pub fn implicit_declaration_name(db: &dyn Db, func: FunctionLoc<'_>) -> Option<smol_str::SmolStr> {
    if func.inner_step(db).is_some() {
        if let Some(member) = vlie_hir_queries::inner_member_item(db, func) {
            return match member {
                vlie_item_tree::MemberItem::Method(method) => {
                    Some(smol_str::SmolStr::new(method.name.as_str()))
                }
                _ => None,
            };
        }
        return vlie_hir_queries::inner_property_item(db, func)
            .map(|property| smol_str::SmolStr::new(property.name.as_str()));
    }
    let file = db.lookup_file(func.file(db))?;
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let name = func
        .function_item(db, tree)
        .map(|item| &item.name)
        .or_else(|| func.property_item(db, tree).map(|property| &property.name))?;
    Some(smol_str::SmolStr::new(name.as_str()))
}

/// For each method or constructor of `candidates`, given as its class and
/// member index, the indices of the value parameters that an argument
/// written at `typed` in the call `expr` of the body of `func` may name:
/// those the other arguments leave open by name and position, where their
/// types fit the parameters they go to. A candidate the arguments don't fit
/// has none. `None` when `expr` is no call with an argument list.
pub fn kotlin_nameable_parameters<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    candidates: &[(vlie_salsa::TypeId<'db>, u32)],
    typed: rowan::TextRange,
) -> Option<Vec<Vec<usize>>> {
    vlie_inference_expressions::named_arguments::nameable_parameters::<
        crate::worklist_walk::WorklistWalk,
    >(db, func, &inference(db, func), expr, candidates, typed)
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    vlie_type_overrides::abstract_members::hierarchy::set_memo_capacity(db, budget);
    vlie_type_overrides::override_table::set_memo_capacity(db, budget);
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    type_diagnostics::set_lru_capacity(db, cap);
    inference_acyclic::set_lru_capacity(db, cap);
    body_inference_with_facts::set_lru_capacity(db, cap);
}
