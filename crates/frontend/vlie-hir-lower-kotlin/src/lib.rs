// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST-to-HIR lowering, class initialization parts, detached
//! lowering, and syntax site recording.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Numeric, character, Boolean and null literals preserve value and suffix. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::literal_kind_preserves_value_and_suffix` |
//! | Out-of-range integers are recorded for diagnostics. | pure data structure or algorithm | — | `tests/it/expressions.rs::overflowing_integer_is_marked_in_the_body` |
//! | Binary operators keep operand order and each distinct operator kind. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::binary_operator_keeps_operands_in_source_order` |
//! | Binary chains preserve grouping through parentheses. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::left_associative_chain_and_parentheses_preserve_tree_shape` |
//! | Cast and type tests distinguish their flags and written type. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::cast_and_type_test_preserve_type_and_flags` |
//! | A callable or class reference distinguishes a type from a value operand. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::callable_refs_distinguish_value_type_and_unqualified_target` |
//! | String interpolation keeps literal parts, expression order, and name positions. | pure data structure or algorithm | REQ-2602 | `tests/it/expressions.rs::string_template_preserves_literal_and_expression_parts` |
//! | An operator-less CST expression lowers to one pointered missing expression. | error path | — | `tests/it/kotlin_absent_operator.rs::expression_without_an_operator_lowers_to_missing` |
//! | Named and positional arguments retain alignment with their values. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::receiverless_call_preserves_type_arguments_and_named_arguments` |
//! | Trailing lambda arguments extend a single invocation and retain its type arguments. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::trailing_lambda_flattens_call_and_keeps_generic_arguments` |
//! | Safe call chains share receiver nodes and walk every expression once. | pure data structure or algorithm | REQ-2603 | `tests/it/call.rs::safe_call_chains_share_receiver_without_duplicate_walk` |
//! | Qualified value invocations preserve the leading receiver argument. | pure data structure or algorithm | REQ-2603 | `tests/it/call.rs::extension_value_invocation_passes_base_before_explicit_argument` |
//! | Local functions keep default values, varargs and return types. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::local_function_signature_keeps_default_and_vararg` |
//! | Each object literal has its own anonymous type identity. | pure data structure or algorithm | REQ-2604 | `tests/it/call.rs::object_literal_has_distinct_type_for_each_creation` |
//! | A generated nest of functions with context parameters lowers without overflowing the call stack. | property over generated input | REQ-9889 | `tests/it/kotlin_synthetic_lowering.rs::deeply_nested_local_fun_with_context_params_does_not_overflow_stack` |
//! | Named context parameters are separate from positional parameters. | pure data structure or algorithm | REQ-6885 | `tests/it/declarations.rs::context_parameters_are_separate_and_anonymous_context_is_wild` |
//! | Parameter defaults remain in declaration order. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::function_parameters_and_defaults_preserve_declaration_order` |
//! | Header-only functions have no body. | pure data structure or algorithm | REQ-2605 | `tests/it/declarations.rs::declaration_only_function_does_not_allocate_recovery_body` |
//! | The initialization parts of a class run in declaration order. | pure data structure or algorithm | REQ-6891 | `tests/it/kotlin_class_initialization.rs::every_part_is_listed_in_the_order_it_runs` |
//! | Class initialization keeps constructor calls, interface delegation, properties and initialization blocks separate. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::class_initialization_keeps_constructor_delegate_property_and_init_order` |
//! | A delegated property reads the value of its own synthetic binding. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::delegated_property_value_uses_the_bound_property` |
//! | A getter has a backing-field binding only when it names field and is not an extension. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::getter_backing_field_is_created_only_when_named` |
//! | Detached defaults are lowered only when the last parameter supplies a default. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::detached_default_requires_the_last_parameter_to_have_a_default` |
//! | Declaration header annotation arguments are separate from the body. | pure data structure or algorithm | — | `tests/it/declarations.rs::declaration_annotation_values_are_separate_and_in_header_order` |
//! | An initializer sees the previous binding, and subsequent code sees the new one. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::declaration_initializer_sees_previous_binding_and_tail_sees_new_binding` |
//! | Destructuring evaluates its input once and skips untyped wildcards. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::destructuring_evaluates_once_and_skips_untyped_underscore` |
//! | A for loop lowers to one iterator call and uses that iterator for hasNext and next. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::for_loop_calls_iterator_has_next_and_next_once_each` |
//! | Do-while puts its condition in the loop step, unlike while. | pure data structure or algorithm | REQ-6893 | `tests/it/statements.rs::while_loop_tests_condition_before_body_and_do_while_uses_step` |
//! | Catch bindings are scoped to their bodies and clauses preserve order. | pure data structure or algorithm | — | `tests/it/statements.rs::try_catches_keep_their_types_bindings_and_finally` |
//! | An absent loop body still leaves a recoverable loop structure. | error path | — | `tests/it/kotlin_synthetic_regions.rs::malformed_do_without_while_preserves_loop_step_and_body` |
//! | When entry alternatives distinguish membership, type tests and else. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::when_alternatives_and_membership_share_one_subject` |
//! | Subjectless when has a synthetic true subject and distinguishes statement position. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::subjectless_when_uses_synthetic_true_and_statement_position` |
//! | Nested parameterless lambdas link to the nearest parameterless ancestor. | pure data structure or algorithm | — | `tests/it/sites.rs::nested_parameterless_lambdas_link_to_nearest_parameterless_ancestor` |
//! | Dotted name chains record each source segment and qualifier position. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::dotted_chain_records_each_name_with_its_source_range` |
//! | Relative source pointers resolve through the current body base. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::relative_source_map_resolves_sites_at_nonzero_body_base` |
//! | Script lowering retains executable statements and error nodes. | error path | — | `tests/it/kotlin_synthetic_lowering.rs::script_statements_lower_destructuring_annotations_blocks_and_errors` |
//! | Plain enum entries call the enum constructor, and entries with a body create an anonymous type. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::enum_entry_with_body_lowers_to_anonymous_creation` |
//! | A secondary constructor runs its delegation before the constructor block. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::secondary_constructor_delegates_to_this_or_super_before_its_block` |
//! | Receiver qualifiers preserve both the supertype and the enclosing class. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::receiver_qualifiers_are_preserved_on_this_and_super` |
//! | A lambda label is retained as its return target. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::explicit_label_survives_lambda_annotation_and_return` |
//! | A lambda's destructured parameters share a binding but use distinct read expressions. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::destructured_lambda_parameter_is_synthetic_and_components_are_separate` |
//! | A when guard is separate from the pattern and branch body. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::when_guard_remains_separate_from_type_and_body` |
//! | A do-while condition sees declarations in its own body. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::do_while_condition_sees_body_local_declarations` |
//! | A synthetically named destructured parameter cannot hide a written binding of that name. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::destructured_lambda_parameter_does_not_shadow_written_identifier` |
//! | A typed destructuring lambda preserves its written type on the synthetic parameter. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::written_destructuring_parameter_type_is_kept_on_lambda` |
//! | A call on a trailing-lambda call result keeps both calls and their argument lists. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::call_after_trailing_lambda_invokes_the_result` |
//! | An empty destructuring parameter retains its type without component declarations. | error path | REQ-6885 | `tests/it/call.rs::empty_destructuring_lambda_keeps_written_type_without_component_statements` |
//! | A safe call records its trailing lambda on the selector call. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::safe_trailing_lambda_is_recorded_on_inner_call` |
//! | A local extension function retains its receiver and type parameter bounds. | pure data structure or algorithm | REQ-6885 | `tests/it/call.rs::local_extension_function_retains_receiver_and_where_bound` |
//! | A member name source range resolves a safe implicit call's enclosing lambda. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::safe_implicit_call_uses_member_name_source_to_find_lambda` |
//! | A when expression in a condition contributes a value, while a loop or if body in statement position does not. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::when_loop_condition_uses_value_but_loop_body_does_not` |
//! | Lambda try and catch tails use the when value, while ordinary statement and finally bodies do not. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::when_in_lambda_try_and_catch_tail_is_used_as_value` |
//! | An empty parenthesized expression retains a missing expression source pointer. | error path | — | `tests/it/recovery.rs::empty_parentheses_are_a_pointered_stand_in` |
//! | A recognized binary operator with no operands retains both missing operands. | error path | — | `tests/it/recovery.rs::recognized_binary_operator_retains_two_absent_operands` |
//! | An absent binary right operand preserves the existing left operand. | error path | — | `tests/it/recovery.rs::binary_operator_keeps_existing_operand_when_rhs_is_absent` |
//! | A missing index preserves the indexed base. | error path | — | `tests/it/recovery.rs::missing_index_does_not_replace_base` |
//! | A field access with no receiver retains its selected name. | error path | — | `tests/it/recovery.rs::field_access_without_receiver_retains_its_name` |
//! | A call with no callee retains a pointered missing receiver. | error path | — | `tests/it/recovery.rs::call_without_callee_uses_a_pointered_missing_receiver` |
//! | A named argument with no value retains its name and missing value source. | error path | — | `tests/it/recovery.rs::malformed_named_argument_keeps_name_and_missing_value` |
//! | An incomplete annotated expression supplies no trailing lambda argument. | error path | — | `tests/it/recovery.rs::empty_annotated_trailing_candidate_is_not_a_lambda_argument` |
//! | A lambda missing its block preserves source errors, parameters and lexical scope. | error path | — | `tests/it/recovery.rs::lambda_without_block_prefers_error_node_to_absent_body` |
//! | An if with no then branch retains an empty branch block. | error path | — | `tests/it/recovery.rs::malformed_if_without_then_branch_gets_an_empty_block` |
//! | A try and catch missing their blocks retain recovery regions. | error path | — | `tests/it/recovery.rs::try_without_body_and_catch_without_block_preserve_recovery_regions` |
//! | An empty labeled expression restores the surrounding label stack. | error path | — | `tests/it/recovery.rs::empty_labeled_expression_has_no_body_and_restores_label_stack` |
//! | A class reference with no operand retains a missing expression. | error path | — | `tests/it/recovery.rs::absent_class_reference_operand_is_an_expression_stand_in` |
//! | A callable reference with an explicit type operand retains that type. | error path | — | `tests/it/recovery.rs::explicit_type_operand_of_class_ref_and_method_ref_is_not_an_expression` |
//! | A literal without a recognized token maps to a missing expression, while a written null remains a null literal. | error path | — | `tests/it/recovery.rs::empty_literal_node_recovers_missing_instead_of_null` |
//! | Deeply nested member classes register in preorder on a default-size stack. | property over generated input | REQ-9889 | `tests/it/kotlin_synthetic_regions.rs::deeply_nested_member_classes_register_on_default_stack` |
//! | Local classes register their nested types, annotations and member metadata once in source order. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::local_classes_register_nested_types_and_header_annotations_in_order` |
//! | An object literal's member classes keep the anonymous parent and the implicit companion name. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::object_literal_member_classes_keep_their_anonymous_parent_and_companion_name` |
//! | Explicit backing fields supply the stored initializer value and type. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::explicit_backing_field_supplies_the_initializer_and_storage_type` |
//! | A detached member links captures and its own parameterless lambdas to their lexical owners. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::detached_member_records_enclosing_implicit_lambda_and_own_inner_lambda` |
//! | Missing or stale syntax pointers leave no derived lexical or class site. | error path | REQ-2602 | `tests/it/sites.rs::missing_source_nodes_leave_no_derived_qualifiers_or_class_sites` |
//! | Local type aliases preserve unlowered captured names and annotation values. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::typealias_in_block_records_unlowered_names_and_keeps_following_value` |
//! | A destructured for parameter reads one next value and scopes its named components to the loop. | pure data structure or algorithm | REQ-6885 | `tests/it/statements.rs::for_destructuring_uses_one_next_and_only_named_components` |
//! | A nullable callable reference preserves its written receiver type and type arguments. | pure data structure or algorithm | REQ-6885 | `tests/it/expressions.rs::nullable_callable_reference_retains_written_receiver_type` |
//! | A short this template reference lowers to the receiver and maps its written name. | pure data structure or algorithm | REQ-2602 | `tests/it/expressions.rs::short_this_template_reference_lowers_as_the_receiver` |
//! | A recovered labeled property retains its initializer or missing source without publishing a binding. | error path | — | `tests/it/recovery.rs::recovered_labeled_property_retains_its_initializer_or_missing_value` |
//! | A when arm without a body retains its missing source and later arms. | error path | — | `tests/it/recovery.rs::when_entry_without_body_keeps_following_arm_and_missing_pointer` |
//! | An empty diet expression stub retains its missing expression source. | error path | — | `tests/it/declarations.rs::empty_diet_expression_stub_retains_pointer_without_fabricating_body_value` |
//! | A backing field without an initializer retains its storage type and does not provide a value body. | pure data structure or algorithm | REQ-6891 | `tests/it/declarations.rs::explicit_backing_field_without_initializer_has_storage_but_no_value_body` |
//! | An init block with no block does not discard the following property initializer. | error path | REQ-6891 | `tests/it/declarations.rs::missing_init_block_keeps_following_property_initialization` |
//! | Unrepresentable template and member ranges cannot identify implicit parameters. | error path that no source file can reach | REQ-2602 | `tests/it/sites.rs::overflowing_template_and_member_ranges_do_not_resolve_implicit_it` |

pub(crate) use vlie_hir_model::*;

mod lower;

pub use lower::annotations::lower_on_kotlin;
pub use lower::class_init::{self, class_init_parts};
pub use lower::detached::{
    lower_detached_kotlin_function, lower_kotlin_default, lower_kotlin_member,
};
pub use lower::lower_kotlin::{self, lower_context_params, lower_script_statements};
