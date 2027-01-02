// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST-to-HIR lowering, field initialization, detached expression
//! lowering, and syntax site recording.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A detached expression uses its own tree and has no method-local bindings | isolated crate boundary | — | `tests/it/expressions.rs::detached_expression_has_its_own_syntax_sites_and_no_method_bindings` |
//! | Every binary token retains its own operation and operand order | pure data structure or algorithm | — | `tests/it/expressions.rs::binary_operators_keep_their_own_kind_and_operand_order` |
//! | Compound assignment retains its operator and value | pure data structure or algorithm | — | `tests/it/expressions.rs::compound_assignments_preserve_operator_and_both_operands` |
//! | An absent operator produces a source-mapped missing expression | error path that no source file can reach | REQ-7607 | `tests/it/java_absent_operator.rs::expression_without_an_operator_lowers_to_missing` |
//! | Qualified creation keeps its outer instance and diamond | pure data structure or algorithm | — | `tests/it/expressions.rs::qualified_constructions_keep_the_outer_expression_and_diamond` |
//! | Method arguments and type arguments retain separate positions | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::invocation_sites_keep_parenthesized_arguments_and_explicit_type_arguments` |
//! | Annotation element values stay outside the executable body | pure data structure or algorithm | REQ-5631 | `tests/it/statements.rs::annotation_lowering_keeps_values_out_of_executable_body` |
//! | A receiver parameter does not become a positional binding | pure data structure or algorithm | — | `tests/it/statements.rs::method_parameters_exclude_receiver_and_preserve_finality` |
//! | A default constructor reports its implicit invocation at the class keyword | pure data structure or algorithm | — | `tests/it/statements.rs::default_constructor_reports_super_at_the_class_keyword` |
//! | Enum constants lower to their own class creations | pure data structure or algorithm | REQ-9313 | `tests/it/statements.rs::enum_constants_lower_as_creations_with_their_own_arguments` |
//! | Local declarators retain their own array dimensions | pure data structure or algorithm | — | `tests/it/statements.rs::local_declarators_keep_dimensions_and_initializer` |
//! | Pattern scopes follow the short circuit outcome | pure data structure or algorithm | — | `tests/it/statements.rs::short_circuit_pattern_scopes_are_open_only_on_the_correct_operand` |
//! | Statements record conditional pattern introductions | pure data structure or algorithm | — | `tests/it/statements.rs::pattern_variables_after_an_abrupt_branch_keep_conditional_scope_rule` |
//! | For updates are a separate step and labeled continue retains its target | pure data structure or algorithm | REQ-6893 | `tests/it/statements.rs::for_update_is_a_separate_step_and_continue_keeps_its_label` |
//! | Enhanced for records its three distinct operations | pure data structure or algorithm | REQ-6899 | `tests/it/statements.rs::enhanced_for_evaluates_source_once_and_keeps_operations_distinct` |
//! | Assertion condition and message are separate expressions | pure data structure or algorithm | REQ-6895 | `tests/it/statements.rs::assert_and_synchronized_keep_condition_message_and_lock_separate` |
//! | Resources each have a separate cleanup inside the written finally | pure data structure or algorithm | REQ-6897 | `tests/it/statements.rs::try_resources_close_independently_inside_the_written_finally` |
//! | The existing value of an expression resource is preserved | pure data structure or algorithm | REQ-6897 | `tests/it/statements.rs::expression_resource_remembers_the_existing_value` |
//! | Colon groups share prior declarations and lower their statements once | pure data structure or algorithm | REQ-2625 | `tests/it/statements.rs::colon_switch_groups_share_prior_declarations_without_duplicating_statements` |
//! | Arrow-form rules do not fall through | pure data structure or algorithm | REQ-2623 | `tests/it/statements.rs::arrow_switch_arms_do_not_fall_through_and_values_remain_expressions` |
//! | A malformed empty case has a missing pattern with its source pointer | error path that no source file can reach | REQ-7607 | `tests/it/java_synthetic_lowering.rs::malformed_empty_case_lowers_to_missing_pattern` |
//! | Recovered flat declarations lower only the initializer after `=` | error path that no source file can reach | REQ-2619 | `tests/it/java_synthetic_lowering.rs::recovered_local_name_and_dimensions_do_not_replace_initializer` |
//! | A for loop without a body retains a backward-only recovery pointer | error path that no source file can reach | REQ-7607 | `tests/it/java_synthetic_lowering.rs::malformed_for_without_body_keeps_update_in_step` |
//! | Field initialization runs at the superclass invocation | pure data structure or algorithm | — | `tests/it/field_initialization.rs::assignment_order_places_initializers_after_an_explicit_super_invocation` |
//! | Delegation assigns fields without running initializers again | pure data structure or algorithm | — | `tests/it/field_initialization.rs::delegated_constructor_assigns_fields_without_running_initializers` |
//! | An undeclared assigned field invalidates the plugin constructor contract | port contract using vlie-test-mocks | — | `tests/it/field_initialization.rs::plugin_rejects_assignments_to_undeclared_fields_before_lowering` |
//! | The file field-initialization context handles declared and local classes | isolated crate boundary | — | `tests/it/java_field_init_context.rs::field_init_context_lowers_declared_and_local_classes_in_its_file` |
//! | The enclosing declaration is recognized for varargs sites | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::safe_varargs_sites_require_both_annotation_and_vararg_parameter` |
//! | Local declaration sites identify sole declarators and later var declarators | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::local_declaration_sites_distinguish_sole_declarator_and_later_var` |
//! | Switch label ranges materialize against a body at a later offset | pure data structure or algorithm | — | `tests/it/lower_java_misc_tests.rs::switch_label_sites_materialize_against_later_body` |
//! | A type annotation remains on its written type | pure data structure or algorithm | REQ-1003 | `tests/it/lower_java_misc_tests.rs::a_java_body_keeps_its_type_use_annotations` |
//! | Unary operators and increments retain the written operation | pure data structure or algorithm | — | `tests/it/expressions.rs::unary_operators_and_increment_forms_keep_their_own_kind` |
//! | Binary chains retain left associativity | pure data structure or algorithm | — | `tests/it/expressions.rs::left_associative_binary_chain_keeps_its_tree` |
//! | Literals retain numeric kind and value | pure data structure or algorithm | — | `tests/it/expressions.rs::literal_tokens_keep_their_kind_and_value` |
//! | Parentheses record the outer range without an extra expression | pure data structure or algorithm | — | `tests/it/expressions.rs::parentheses_keep_the_outer_range_but_no_extra_hir_expression` |
//! | Calls preserve receiver argument order and type arguments | pure data structure or algorithm | — | `tests/it/expressions.rs::calls_keep_receiver_explicit_type_arguments_and_argument_order` |
//! | Anonymous creation preserves member records without lowering member bodies | pure data structure or algorithm | — | `tests/it/expressions.rs::anonymous_classes_keep_members_without_lowering_their_bodies` |
//! | Array dimensions and initializers occupy separate fields | pure data structure or algorithm | — | `tests/it/expressions.rs::array_dimensions_and_initializers_are_distinct` |
//! | Constructor and expression method references retain their different qualifiers | pure data structure or algorithm | — | `tests/it/expressions.rs::method_reference_distinguishes_constructor_type_and_expression_receiver` |
//! | Lambda parameters retain their written type and finality | pure data structure or algorithm | — | `tests/it/expressions.rs::lambda_parameters_record_types_and_mutability_in_the_lambda_scope` |
//! | Qualified keywords preserve the qualifier and class literals preserve the type | pure data structure or algorithm | — | `tests/it/expressions.rs::class_literals_and_qualified_keywords_keep_the_written_types_and_names` |
//! | Array access records the selection token | pure data structure or algorithm | — | `tests/it/expressions.rs::array_access_preserves_receiver_index_and_selection_token` |
//! | Ternary branches see only the pattern bindings of their outcome | pure data structure or algorithm | — | `tests/it/expressions.rs::ternary_pattern_binding_is_visible_only_in_the_correct_branch` |
//! | A mixed-style lambda recovers its implicitly typed parameter as missing | pure data structure or algorithm | REQ-7607 | `tests/it/expressions.rs::mixed_lambda_parameter_styles_keep_explicit_parameter_and_recover_missing_one` |
//! | A class without blank final fields or initializer blocks has no field initialization body | pure data structure or algorithm | — | `tests/it/field_initialization.rs::initialization_without_blank_final_fields_or_blocks_has_no_body` |
//! | A non-Java file has no Java field initialization context | pure data structure or algorithm | — | `tests/it/field_initialization.rs::non_java_file_has_no_java_field_initializer_context` |
//! | A compact constructor keeps record field and parameter bindings distinct | pure data structure or algorithm | — | `tests/it/field_initialization.rs::compact_constructor_initializes_record_fields_with_distinct_component_bindings` |
//! | A declaration-only method allocates no expression body | pure data structure or algorithm | — | `tests/it/statements.rs::declaration_without_body_does_not_allocate_an_expression` |
//! | A compact constructor gets its parameters from the record components | pure data structure or algorithm | — | `tests/it/statements.rs::compact_constructor_has_record_component_parameters` |
//! | An explicit constructor invocation suppresses implicit invocation | pure data structure or algorithm | — | `tests/it/statements.rs::explicit_constructor_invocation_prevents_an_implicit_super_call` |
//! | A field declaration keeps each initializer associated with its own name | pure data structure or algorithm | — | `tests/it/statements.rs::declaration_initializers_are_selected_by_declarator_name` |
//! | A duplicate pattern name is reported at its conflicting operator | pure data structure or algorithm | — | `tests/it/statements.rs::duplicate_pattern_names_on_or_record_one_conflict_at_the_operator` |
//! | A conditional operator records each conflicting pattern name once across all paired introduction sets | pure data structure or algorithm | — | `tests/it/statements.rs::ternary_duplicate_pattern_conflicts_are_unique_at_the_question_mark` |
//! | Do-while evaluates its condition in the continuation step | pure data structure or algorithm | REQ-6893 | `tests/it/statements.rs::while_and_do_while_have_distinct_continue_paths` |
//! | A single catch binding differs from an implicitly final union catch | pure data structure or algorithm | — | `tests/it/statements.rs::union_catch_is_immutable_and_single_catch_is_mutable` |
//! | Expression and statement source pointers round-trip | pure data structure or algorithm | — | `tests/it/lower_java_misc_tests.rs::source_map_round_trip_java` |
//! | Switch expressions preserve yield even when targeting an older release | pure data structure or algorithm | — | `tests/it/lower_java_misc_tests.rs::parenthesized_yield_in_switch_expression_remains_a_yield` |
//! | A parenthesized yield lowers as a call below Java 14 | pure data structure or algorithm | REQ-5265 | `tests/it/lower_java_misc_tests.rs::parenthesized_yield_is_a_call_below_java_14` |
//! | A legacy yield call excludes its argument list from argument sites | pure data structure or algorithm | REQ-5265 | `tests/it/lower_java_misc_tests.rs::legacy_yield_call_sites_exclude_the_argument_list` |
//! | Creation sites distinguish the argument list from an anonymous class body | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::creation_sites_distinguish_new_keyword_argument_end_and_anonymous_body` |
//! | Name chains stop at non-name primary expressions | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::name_chains_exclude_field_access_through_a_call` |
//! | Intersection casts retain separate component sites | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::intersection_cast_sites_keep_every_component_and_the_opening_parenthesis` |
//! | Union catches retain distinct alternative sites | pure data structure or algorithm | — | `tests/it/syntax_sites.rs::union_catch_sites_preserve_alternative_type_ranges` |
//! | A flat resource annotation does not take the initializer slot | error path that no source file can reach | REQ-2619 | `tests/it/java_synthetic_lowering.rs::annotated_flat_twr_synthetic_cst_skips_annotation_child` |
//! | A record pattern keeps its type despite a preceding annotation | error path that no source file can reach | — | `tests/it/java_synthetic_lowering.rs::annotated_record_pattern_preserves_type` |
//! | A qualifier annotation does not replace a method reference type | error path that no source file can reach | REQ-2620 | `tests/it/java_synthetic_lowering.rs::annotated_method_ref_qualifier_site_skips_annotation` |
//! | A missing method reference name is distinct from a written new keyword | error path that no source file can reach | — | `tests/it/java_synthetic_lowering.rs::missing_method_ref_name_lowers_to_missing_name_and_preserves_new` |
//! | A recognized operator with an absent operand preserves its backward pointer | error path that no source file can reach | REQ-7607 | `tests/it/java_synthetic_lowering.rs::binary_operator_with_missing_rhs_has_a_backward_only_recovery_pointer` |
//! | Empty parentheses retain a recovery span | error path that no source file can reach | REQ-7607 | `tests/it/java_synthetic_lowering.rs::empty_parentheses_are_a_source_mapped_missing_expression` |
//! | A recovered name points to the error child | error path that no source file can reach | REQ-7607 | `tests/it/java_synthetic_lowering.rs::malformed_name_selects_missing_with_its_error_child_pointer` |
//! | A truncated constructor retains an end range within its body | pure data structure or algorithm | — | `tests/it/java_empty_constructor.rs::constructor_missing_closing_brace_has_a_bounded_end_range` |
//! | A recognized binary operator with two absent operands keeps distinct mapped slots | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::operator_with_no_operands_keeps_both_recovery_slots` |
//! | Unary and postfix operators keep their operation when the target is absent | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::unary_and_postfix_with_no_operand_keep_operator_and_recovery_span` |
//! | Nested empty parentheses retain both the missing span and outer parentheses | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::nested_empty_parentheses_record_outer_parenthesized_range` |
//! | Recovery assignment retains distinct target and value slots | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovery_assignment_keeps_separate_target_and_value_slots` |
//! | A conditional expression keeps three distinct absent operands | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::entirely_missing_ternary_operands_keep_three_distinct_slots` |
//! | A missing cast type is an error type and its absent expression is mapped | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::missing_cast_operand_and_target_have_distinct_recovery_representations` |
//! | A recovered instanceof retains an error target type and mapped absent operand | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::missing_instanceof_operand_is_mapped_and_type_is_recovered` |
//! | Recovered if and loop statements keep mapped children and loop continuation shape | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::empty_if_and_loop_statements_keep_recovery_children` |
//! | An empty malformed basic for is one mapped missing expression | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::malformed_empty_for_is_one_mapped_missing_expression` |
//! | Absent throw and assert expressions map to their owning statement | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::absent_throw_and_assert_values_stay_at_the_statement_span` |
//! | Synchronized recovery keeps distinct mapped lock and body children | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::absent_synchronized_lock_and_body_are_both_recovered` |
//! | An empty try retains a mapped body without inventing clauses | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::empty_try_keeps_recovery_body_and_no_fake_clauses` |
//! | A missing lambda body keeps the written parameter and mapped body slot | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::missing_lambda_body_keeps_lambda_parameter_and_recovery_pointer` |
//! | A method name after `::` cannot substitute for an absent qualifier | error path that no source file can reach | — | `tests/it/recovery.rs::method_reference_without_qualifier_preserves_its_method_name` |
//! | Primitive types in recovered name syntax preserve their own array element types | error path that no source file can reach | — | `tests/it/recovery.rs::method_reference_primitive_name_encoding_preserves_all_primitive_array_types` |
//! | A qualified class-type name lowers every written selection with its own dot site | error path that no source file can reach | — | `tests/it/recovery.rs::wrapped_qualified_type_as_name_keeps_each_selection` |
//! | Recovered type argument name nodes lower to their corresponding types | error path that no source file can reach | — | `tests/it/recovery.rs::recovered_type_arguments_encoded_as_names_keep_their_types` |
//! | A recovered local without `=` has no initializer | error path that no source file can reach | REQ-2619 | `tests/it/recovery.rs::flat_local_without_initializer_has_a_let_without_value` |
//! | Missing receiver and missing selected name recover independently | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_member_selection_distinguishes_missing_receiver_and_missing_name` |
//! | A call with an absent receiver keeps its written method name | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_call_with_dot_but_no_receiver_keeps_its_name` |
//! | Method reference type arguments after `::` do not become a qualifier | error path that no source file can reach | — | `tests/it/recovery.rs::method_reference_without_qualifier_preserves_explicit_type_arguments` |
//! | A missing switch selector is mapped and no arms are fabricated | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::empty_switch_keeps_missing_selector_and_zero_arms` |
//! | A resource without an initializer retains the declaration and its own cleanup | error path that no source file can reach | REQ-6897 | `tests/it/recovery.rs::recovered_resource_without_initializer_and_body_keeps_declaration_and_close` |
//! | A catch without a block retains its binding and mapped absent clause body | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_catch_without_block_keeps_the_binding_and_missing_clause_body` |
//! | An expression statement with no expression retains its source span | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_expression_statement_without_child_is_a_mapped_missing_expression` |
//! | A recovered labeled statement retains its label and mapped absent child | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_labeled_statement_without_body_keeps_label_and_missing_child` |
//! | An enhanced for retains its continuation shape with a missing source and body | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_enhanced_for_with_absent_source_and_body_keeps_iteration_shape` |
//! | An anonymous enum constant missing name and arguments retains the constant site | error path that no source file can reach | REQ-9313 | `tests/it/recovery.rs::malformed_enum_constant_without_name_or_arguments_reports_at_constant` |
//! | An empty literal syntax node lowers to a mapped missing expression | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::empty_literal_node_recovers_missing_instead_of_null` |
//! | A colon-form guard introduces its bindings only within that group | pure data structure or algorithm | — | `tests/it/remaining.rs::switch_colon_guard_introduces_bindings_into_its_own_group` |
//! | A recovered trailing arrow rule remains separate from the preceding colon group | pure data structure or algorithm | REQ-2623 | `tests/it/remaining.rs::recovered_mixed_switch_keeps_trailing_rule_separate` |
//! | Nested record patterns introduce named components while omitting wildcards | pure data structure or algorithm | — | `tests/it/remaining.rs::nested_record_pattern_ignores_unnamed_components_and_keeps_source_order` |
//! | Nested labels preserve the statement-level introduction rule and scope | pure data structure or algorithm | — | `tests/it/remaining.rs::labels_around_if_preserve_its_conditional_pattern_introduction` |
//! | Enhanced for retains declared dimensions after the variable name | pure data structure or algorithm | — | `tests/it/remaining.rs::enhanced_for_preserves_dimensions_after_the_variable_name` |
//! | A local interface retains its superinterfaces and its member type parent | pure data structure or algorithm | — | `tests/it/remaining.rs::local_interface_records_its_superinterfaces_and_member_types` |
//! | Member annotations on enum constant bodies are excluded from executable roots | pure data structure or algorithm | REQ-5631 | `tests/it/remaining.rs::annotation_values_on_enum_constant_member_types_are_not_runtime_expressions` |
//! | Invocation sites distinguish conditional and parenthesized lambda bodies | pure data structure or algorithm | — | `tests/it/remaining.rs::java_sites_distinguish_conditional_and_parenthesized_lambda_bodies` |
//! | Implicit lambda and enhanced for variables retain their written inference sites | pure data structure or algorithm | — | `tests/it/remaining.rs::inferred_lambda_and_enhanced_for_variables_point_to_name_or_var_keyword` |
//! | A safe-varargs constructor site retains its constructor and privacy flags | pure data structure or algorithm | — | `tests/it/remaining.rs::safe_varargs_constructor_site_keeps_private_constructor_flag` |
//! | A local class site retains its annotations and containing switch group | pure data structure or algorithm | — | `tests/it/remaining.rs::local_class_sites_keep_annotations_and_the_enclosing_case_range` |
//! | The field-init adapter consumes plugin assignment contracts and modified field facts | port contract using vlie-test-mocks | — | `tests/it/field_initialization.rs::field_initialization_context_reads_plugin_assignments_and_modifications` |
//! | A plugin constructor without initialization facts has no tracking body | port contract using vlie-test-mocks | — | `tests/it/field_initialization.rs::field_initialization_context_rejects_plugin_constructor_without_initialization_contract` |
//! | Selected names after a dot cannot become missing qualifiers | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_member_name_after_dot_does_not_replace_missing_receiver` |
//! | Calls without a callable name recover it as missing | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::recovered_call_with_no_callee_does_not_invent_an_invocation_name` |
//! | Sized array dimensions precede the first unsized dimension | error path that no source file can reach | — | `tests/it/recovery.rs::recovered_array_creation_ends_sized_dimensions_at_the_first_empty_brackets` |
//! | Unsized array creation preserves remaining element array depth | error path that no source file can reach | — | `tests/it/recovery.rs::recovered_unsized_array_with_no_initializer_keeps_element_array_depth` |
//! | An absent explicit type argument preserves the index of its written successor | error path that no source file can reach | — | `tests/it/recovery.rs::incomplete_explicit_type_argument_entries_keep_later_arguments_and_their_indices` |
//! | Constructor references encoded as nested name selections retain their type qualification | error path that no source file can reach | REQ-2620 | `tests/it/recovery.rs::qualified_name_constructor_reference_keeps_type_qualification` |
//! | An empty class type encoded as a name expression recovers as missing | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::empty_wrapped_type_name_recovers_missing_instead_of_inventing_a_name` |
//! | Recovered block and if expressions preserve their children | error path that no source file can reach | REQ-7607 | `tests/it/recovery.rs::malformed_block_and_if_used_as_expressions_preserve_their_children` |
//! | Malformed basic for headers retain only the update before an extra semicolon | error path that no source file can reach | REQ-6893 | `tests/it/recovery.rs::recovered_for_ignores_nodes_after_an_extra_header_semicolon` |
//! | Enhanced for with a missing source still lowers its written annotation values | error path that no source file can reach | REQ-5631 | `tests/it/recovery.rs::recovered_annotated_enhanced_for_without_source_still_lowers_annotation_values` |
//! | Interleaved recovered switch groups and rules retain their arm and site order | pure data structure or algorithm | REQ-2625 | `tests/it/remaining.rs::recovered_interleaved_switch_rules_keep_arm_source_order` |
//! | A colon label immediately before a recovered arrow rule is retained in an empty arm | pure data structure or algorithm | REQ-2625 | `tests/it/remaining.rs::recovered_label_only_group_preceding_a_rule_keeps_its_label` |
//! | Annotated resources, final iteration bindings, and catch bindings retain separate scopes and annotation values | pure data structure or algorithm | REQ-5631 | `tests/it/remaining.rs::annotated_resource_iteration_and_catch_keep_values_outside_the_executable_body` |
//! | Annotation value lowering retains an error node without consuming a statement. | error path that no source file can reach | — | `tests/it/recovery.rs::malformed_java_annotation_keeps_error_node_and_skips_statement_child` |
//! | Unrepresentable source offsets produce no Java diagnostic sites. | error path that no source file can reach | REQ-2602 | `tests/it/syntax_sites.rs::overflowing_source_ranges_do_not_create_java_syntax_sites` |
//! | A missing selection receiver cannot turn a recovered constructor reference into a type. | error path | REQ-7607 | `tests/it/recovery.rs::recovered_constructor_reference_does_not_treat_a_post_dot_name_as_qualifier` |

pub(crate) use vlie_hir_model::*;

mod lower;

pub use lower::annotations::lower_on_java;
pub use lower::detached_java::lower_detached_java_expression;
pub use lower::java_field_init::{FieldInitBody, JavaFieldInitLowering};
pub use lower::lower_java::{
    self, FieldInit, lower_default_constructor, lower_enum_constant, lower_field_initializer,
    lower_function_body, lower_params,
};
