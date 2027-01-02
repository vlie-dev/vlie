// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-free Java CST syntax and version-gate validation checks.
//!
//! Diagnostic codes are defined in [`vlie_diagnostics::DiagnosticKind`].
//!
//! # Testing
//!
//! Each check is selected from the public registry by name and diagnostic
//! kind. Its input is a small, in-memory CST and a target release. The
//! runner supplies the same traversal context as the production entry
//! point. No project, compiler process, or Salsa database is needed.
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Registry declares its language, kind and code | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::registry_exposes_language_scope_and_diagnostic_ownership` |
//! | Annotation default values require annotation interfaces | pure data structure or algorithm | REQ-5377 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::annotation_default_value_belongs_to_annotation_methods` |
//! | Record patterns cannot carry annotations | pure data structure or algorithm | REQ-5378 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::annotation_on_record_pattern` |
//! | Jump targets respect switch expressions | pure data structure or algorithm | REQ-8171 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::switch_expression_is_a_jump_boundary` |
//! | Detached documentation comments are flagged | pure data structure or algorithm | REQ-5691 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::dangling_doc_comment_when_another_comment_supersedes_it` |
//! | Each deprecated field declarator needs an annotation | pure data structure or algorithm | REQ-5724 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::deprecation_reports_each_declarator_of_a_field` |
//! | Shared documentation comments report one syntax problem | pure data structure or algorithm | REQ-5329 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::doc_comment_shared_by_field_declarators_is_reported_once` |
//! | A continue label target kind takes precedence over an intervening switch expression | pure data structure or algorithm | REQ-5380 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::continue_checks_label_kind_before_crossing_switch_expression` |
//! | Label scopes identify duplicates and unresolved labels | pure data structure or algorithm | REQ-4353 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::labelled_jumps_bind_to_the_correct_target` |
//! | Lambda parameters share a parameter style | pure data structure or algorithm | REQ-4166, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::lambda_parameter_styles_cannot_mix` |
//! | Only bare empty if bodies without else are flagged | pure data structure or algorithm | REQ-5290 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::empty_if_body_has_no_effect_without_else` |
//! | Integer bounds include directly negated minimum values | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::decimal_integer_bounds_include_only_directly_negated_minimum` |
//! | Floating-point range uses literal precision and radix | pure data structure or algorithm | REQ-4067, REQ-4068 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::hexadecimal_float_range_checks_rounding_and_nonzero_significand` |
//! | Nameless labels and parameterless lambda recovery produce no spurious errors | pure data structure or algorithm | REQ-4353, REQ-4166 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::nameless_recovery_label_and_parameterless_lambda_do_not_invent_errors` |
//! | Missing switch keyword does not produce an invented diagnostic range | pure data structure or algorithm | REQ-5392 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::empty_switch_recovery_requires_its_keyword_for_diagnostic_range` |
//! | SafeVarargs recovery without a name does not invent an anchor | pure data structure or algorithm | REQ-6029 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::safe_varargs_missing_name_does_not_invent_an_anchor` |
//! | Method-only conflicts report the later modifier token | pure data structure or algorithm | REQ-4208 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::method_only_modifier_conflicts_report_the_later_token` |
//! | A leading static local type modifier is owned by the parser | pure data structure or algorithm | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::a_static_local_type_starting_a_statement_is_owned_by_the_parser` |
//! | Pattern modifier errors keep the compiler anchor | pure data structure or algorithm | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::pattern_modifier_errors_keep_the_type_or_unnamed_pattern_offset` |
//! | A recovered colonless case still checks guard bindings | pure data structure or algorithm | REQ-5386 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::recovered_case_without_colon_still_checks_for_guard_bindings` |
//! | Recovered constructors require an actual name | pure data structure or algorithm | REQ-5323 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::constructor_recovery_requires_an_actual_name` |
//! | Recovered annotation elements without value nodes keep their ranges | pure data structure or algorithm | REQ-5321 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::recovered_annotation_element_without_value_node_keeps_its_own_range` |
//! | Recovered record extends without a header uses its clause range | pure data structure or algorithm | REQ-4801 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::recovered_record_extends_without_header_uses_its_clause_range` |
//! | A detached underscore has no unnamed declaration owner | pure data structure or algorithm | REQ-6826 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::detached_underscore_does_not_declare_an_unnamed_variable` |
//! | An incomplete switch rule retains an available gate range | pure data structure or algorithm | REQ-5257 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::incomplete_switch_rule_uses_the_keyword_or_the_whole_rule_range` |
//! | Malformed integer digits belong to lexical diagnostics | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::malformed_integer_literals_are_left_to_lexical_diagnostics` |
//! | Integer bounds depend on radix and token suffix | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::integer_limits_are_based_on_radix_and_token_suffix` |
//! | Literal checks ignore tokens nested in recovery children | pure data structure or algorithm | REQ-4066, REQ-4067 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::literal_checks_ignore_tokens_inside_recovery_children` |
//! | An absent long suffix cannot receive the signed minimum exception | error path | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::recovered_long_token_without_suffix_does_not_get_the_minimum_exception` |
//! | Detached functional expressions have no reaching target context | error path | REQ-5412, REQ-5413 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::detached_functional_expression_has_no_reaching_target_context` |
//! | Parameterized var signatures leave restriction to attribution | pure data structure or algorithm | REQ-4187, REQ-5481 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::parameterized_var_signatures_leave_the_restriction_to_attribution` |
//! | Nameless var declarators retain token or EOF anchors | error path | REQ-4219 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::nameless_var_declarators_use_the_following_token_or_their_own_range` |
//! | Recovered array element types preserve varargs reifiability fallback | error path | REQ-5794, REQ-4868 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::recovered_varargs_array_element_preserves_reifiability_fallback` |
//! | Restricted names require exactly one direct identifier | error path | REQ-4187, REQ-5262, REQ-5401 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::restricted_names_require_exactly_one_identifier_in_recovery_nodes` |
//! | Detached classes use top-level modifier permissions | error path | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::a_detached_class_uses_top_level_modifier_permissions` |
//! | Recovered enum bodies use enum constructor permissions | error path | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::a_recovered_class_body_inherits_enum_constructor_permissions` |
//! | Nameless catch modifiers retain their source anchors | error path | REQ-4214 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::an_illegal_catch_modifier_without_a_parameter_name_reports_at_the_modifier` |
//! | Interface and annotation fields require a separator for an equals error | error path | REQ-6837 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::interface_field_without_its_separator_does_not_invent_an_equals_error` |
//! | Nameless record fields use their declaration range | error path | REQ-4805 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::a_record_field_without_a_name_reports_its_declaration_range` |
//! | Static inner member class recovery anchors the modifier without a keyword | error path | REQ-4209, REQ-5257 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::static_member_class_without_keyword_reports_modifier_at_its_own_start` |
//! | Detached class bodies have no enclosing feature-gate owner | error path | REQ-5257 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::detached_class_body_has_no_inner_class_or_interface_owner` |
//! | Sealing gates require the declaration owner and complete spelling | error path | REQ-5252 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::sealing_version_gate_requires_a_class_or_interface_and_complete_modifier` |
//! | Abstract and native methods cannot declare bodies | pure data structure or algorithm | REQ-4205, REQ-4206, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::method_bodies_are_forbidden_with_abstract_or_native` |
//! | Escaped floating-point spelling retains raw diagnostic ranges | pure data structure or algorithm | REQ-4067, REQ-4068 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::escaped_float_spelling_preserves_raw_diagnostic_ranges` |
//! | Escaped integer spelling preserves bounds and negated minimum | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::escaped_integer_spelling_preserves_bounds_and_negated_minimum` |
//! | A rejected var declarator reports a missing semicolon at its last token | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::rejected_var_declarator_reports_missing_semicolon_at_last_token` |
//! | Duplicate modifiers report the repeated token | pure data structure or algorithm | REQ-4207 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::modifier_list_rejects_repeated_and_incompatible_tokens` |
//! | Modifier permissions depend on declaration context | pure data structure or algorithm | REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/modifier.rs::type_and_member_modifier_rows_choose_the_contextual_permissions` |
//! | Varargs must follow fixed parameters and be unique | pure data structure or algorithm | REQ-4203, REQ-4204, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::vararg_parameter_order_and_multiplicity` |
//! | Functional expressions require a target type context | pure data structure or algorithm | REQ-5412, REQ-5413 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::functional_expressions_require_target_type_context` |
//! | Restricted identifiers depend on release | pure data structure or algorithm | REQ-5262, REQ-5264 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::restricted_type_names_warn_only_below_the_restriction` |
//! | Unbraced statement bodies cannot declare types or variables | pure data structure or algorithm | REQ-4175, REQ-4177 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::declarations_cannot_be_unbraced_statements` |
//! | Array creation dimensions and initializer shapes | pure data structure or algorithm | REQ-8172 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::array_creation_needs_dimensions_or_initializer_and_never_both` |
//! | Switch expressions require cases and unique default labels | pure data structure or algorithm | REQ-5392, REQ-5381 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::switch_label_structure_requires_a_nonempty_expression_and_unique_default` |
//! | Text block stripping finds trailing whitespace | pure data structure or algorithm | REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::stripped_closing_line_and_content_trailers_count` |
//! | Text block indentation examines the removed prefix | pure data structure or algorithm | REQ-4072 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::indentation_checks_only_the_removed_common_prefix` |
//! | Try statements require resources, catch or finally | pure data structure or algorithm | REQ-4168 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::try_without_resources_requires_catch_or_finally` |
//! | Type members respect their owner kind | pure data structure or algorithm | REQ-4802, REQ-4803, REQ-4804, REQ-4805 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::type_members_respect_owner_kind` |
//! | Inferred locals require one initialized non-array declarator | pure data structure or algorithm | REQ-4218, REQ-4219, REQ-4220, REQ-8146 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::var_declarations_need_one_initialized_non_array_variable` |
//! | Varargs reifiability guards heap pollution | pure data structure or algorithm | REQ-5794 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::varargs_heap_pollution_depends_on_reifiability` |
//! | Forced preview reports each accepted use at its compiler offset | pure data structure or algorithm | REQ-6810 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::forced_preview_keeps_the_reported_offset_for_every_use` |
//! | Dedicated gates accept their final language release | pure data structure or algorithm | REQ-5250, REQ-5251, REQ-5253, REQ-5254, REQ-5255 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::dedicated_feature_gates_distinguish_last_unsupported_and_first_final_release` |
//! | A direct visit of a context-only check needs traversal state | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::context_only_check_requires_the_traversal_context` |
//! | Default-context adapters match ordinary traversal at the default target | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs::direct_context_adapter_applies_the_default_target_to_registered_nodes` |
//! | Direct visits leave unrelated syntax kinds alone | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs::direct_checks_do_not_report_diagnostics_on_unrelated_kinds` |
//! | Inner class static members depend on release and constant-variable rules | pure data structure or algorithm | REQ-5257, REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::static_members_of_inner_classes_depend_on_member_and_release` |
//! | A combined case default is a pattern-switch feature with precedence over label checks | pure data structure or algorithm | REQ-5255, REQ-5381 | `tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs::case_default_requires_pattern_switch_and_preserves_feature_precedence` |
//! | Unnamed patterns and names obey the context and preview release | pure data structure or algorithm | REQ-6823, REQ-6826 | `tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs::unnamed_names_and_patterns_obey_declaration_context` |
//! | Restricted type warnings omit unchecked positions and anchor local names | pure data structure or algorithm | REQ-5264 | `tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs::restricted_type_warnings_skip_unchecked_positions_and_anchor_variable_names` |
//! | A guard binds only variables it actually declares | pure data structure or algorithm | REQ-5386 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::guarded_unnamed_patterns_only_bind_variables_declared_by_the_guard` |
//! | Undefined labels are separate from jump errors and old yield calls | pure data structure or algorithm | REQ-4401, REQ-5265 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::undefined_labels_are_not_unlabelled_jumps_and_old_yield_calls_are_not_statements` |
//! | Bare default is checked only where pattern switch exists | pure data structure or algorithm | REQ-4181 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::bare_default_uses_pattern_switch_feature` |
//! | Contextual record component modifiers retain the entire offending span | pure data structure or algorithm | REQ-4815 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::record_component_contextual_modifier_spans_are_exact` |
//! | Restricted type uses preserve record header positions and pattern context | pure data structure or algorithm | REQ-4187 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::restricted_simple_type_uses_and_record_header_positions` |
//! | For headers differ from statement bodies and unavailable types take precedence | pure data structure or algorithm | REQ-4175, REQ-4177 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::variable_statement_body_is_distinct_from_for_header_and_type_feature_gates` |
//! | Var lambda parameters are explicitly typed below the restriction release | pure data structure or algorithm | REQ-4166 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::old_var_lambda_parameter_is_an_explicit_type` |
//! | Contextual modifier conflicts and repetitions report the later modifier | pure data structure or algorithm | REQ-4207, REQ-4208 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::contextual_modifiers_detect_repetitions_and_conflicts_in_both_orders` |
//! | Annotated array pairs and lambda brackets distinguish var rules | pure data structure or algorithm | REQ-4218, REQ-4219, REQ-4220 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::var_arrays_and_annotated_outer_brackets_have_distinct_parser_rules` |
//! | Native and abstract body diagnostics respect their individual ownership | pure data structure or algorithm | REQ-4205, REQ-4206 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::native_and_abstract_method_body_diagnostics_use_independent_ownership` |
//! | A local modifier list is independent of lambda varargs parameter rules | pure data structure or algorithm | REQ-4203, REQ-4204, REQ-4210 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs::local_modifier_lists_and_lambda_varargs_respect_their_own_context` |
//! | Enum comment queues depend on annotation and name position | pure data structure or algorithm | REQ-5711 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::enum_comment_queue_depends_on_annotation_and_name_position` |
//! | Foreach comment queues save inside their header and drop before the keyword | pure data structure or algorithm | REQ-5714 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::foreach_saves_inside_its_header_and_drops_before_the_keyword` |
//! | Switch comment queues drop after empty and nonempty groups | pure data structure or algorithm | REQ-5714 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::switch_statement_groups_drop_after_empty_and_nonempty_groups` |
//! | Initializer and anonymous body drops discard pending comments | pure data structure or algorithm | REQ-5714 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::initializer_and_anonymous_body_drop_the_pending_queue` |
//! | Only one Markdown line at file start is a shebang | pure data structure or algorithm | REQ-5625 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::only_a_single_markdown_line_at_file_start_is_a_shebang` |
//! | An empty documentation comment does not hide a later declaration | pure data structure or algorithm | REQ-5329 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::empty_doc_comment_does_not_hide_the_next_declaration` |
//! | Overlapping recovered declarations share one documentation diagnostic | pure data structure or algorithm | REQ-5329 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::overlapping_recovered_declarations_report_a_shared_comment_once` |
//! | Empty recovery nodes do not consume pending comments | pure data structure or algorithm | REQ-5714 | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::empty_recovery_nodes_do_not_consume_the_comment_queue` |
//! | Documentation direct checks require a file root | pure data structure or algorithm | — | `tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs::documentation_checks_require_a_file_root_for_direct_visits` |
//! | Pattern fallthrough needs a later nonempty colon-form group. | pure data structure or algorithm | REQ-5386 | `tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs::switch_pattern_fallthrough_requires_a_later_statement_group` |
//! | Anonymous and enum constant bodies cannot declare constructors | pure data structure or algorithm | REQ-5323 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::anonymous_and_enum_constant_bodies_cannot_declare_named_constructors` |
//! | Nameless deprecated declarations do not invent anchors | pure data structure or algorithm | REQ-5724 | `tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs::nameless_deprecated_declarations_do_not_invent_diagnostic_anchors` |
//! | Parenthesized yield statements warn before Java 14 | pure data structure or algorithm | REQ-5265 | `tests/crates/vlie-syntax-check-java-tests/src/cases/version_context.rs::parenthesized_yield_statement_is_a_future_call_only_before_java_14` |
//! | Text-block Unicode line splitters differ from lexer line terminators | pure data structure or algorithm | REQ-4072, REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::unicode_line_splitters_are_independent_of_lexer_line_terminators` |
//! | Text-block supplementary characters and whitespace use the correct classifications | pure data structure or algorithm | REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::supplementary_text_and_unicode_whitespace_use_character_indentation` |
//! | Escaped tabs and line terminators are translated before checking indentation | pure data structure or algorithm | REQ-4072, REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::escaped_tabs_and_line_terminators_are_translated_before_comparing_indentation` |
//! | Incomplete lexical text blocks emit no whitespace warnings | pure data structure or algorithm | REQ-4072, REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::incomplete_text_block_lexical_errors_do_not_create_whitespace_warnings` |
//! | Recovered text blocks require a legal opening line and closing delimiter | pure data structure or algorithm | REQ-4072, REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/text_block.rs::synthetic_text_block_tokens_require_a_legal_opening_line_and_closing_delimiter` |
//! | Integer radix and suffix ranges hold for neighboring magnitudes | pure data structure or algorithm | REQ-4066 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::radix_and_suffix_boundaries_hold_for_neighboring_magnitudes` |
//! | Hexadecimal floating-point midpoint rounding observes finite limits | pure data structure or algorithm | REQ-4067, REQ-4068 | `tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs::hexadecimal_float_halfway_rounding_uses_even_and_nonzero_rules` |
//! | Mixed lambda parameter styles depend on source level and all parameters | pure data structure or algorithm | REQ-4166 | `tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs::mixed_lambda_parameter_diagnostics_are_independent_of_parameter_order` |
//! | Mixed switch styles report the first disagreement only | pure data structure or algorithm | REQ-4165 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::first_switch_style_disagreement_has_one_diagnostic_even_with_later_disagreements` |
//! | Resource field qualifiers are independent of variable-access shape | pure data structure or algorithm | REQ-5489 | `tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs::try_resources_distinguish_qualifiers_from_resource_expressions` |
//! | Empty annotation extends clauses emit point ranges without panicking | error path | REQ-7605 | `tests/crates/vlie-syntax-check-java-tests/src/modules/annotation_syntax.rs::annotation_interface_extends_falls_back_to_list_range_when_no_type_child_exists` |
//! | Deprecation direct visits guard against unrelated syntax kinds | error path | REQ-5724 | `tests/crates/vlie-syntax-check-java-tests/src/modules/deprecation.rs::direct_visit_on_unrelated_kinds_emits_zero_diagnostics` |
//! | Default modifiers are validated for duplicates, placement, and local or catch contexts | pure data structure or algorithm | REQ-4207, REQ-4209 | `tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs::default_keyword_duplicate_disallowed_local_catch_and_valid_cases` |
//! | Method-only abstract conflicts stay silent on non-method declarations | pure data structure or algorithm | REQ-4208 | `tests/crates/vlie-syntax-check-java-tests/src/modules/modifier.rs::abstract_native_and_abstract_synchronized_on_class_emit_only_modifier_not_allowed` |
//! | Record components enforce varargs order and multiplicity | pure data structure or algorithm | REQ-4203, REQ-4204 | `tests/crates/vlie-syntax-check-java-tests/src/modules/params.rs::record_component_varargs_order_and_multiplicity_regression` |
//! | Local sealed types in blocks and switch cases keep the full modifier range | pure data structure or algorithm | REQ-4801 | `tests/crates/vlie-syntax-check-java-tests/src/modules/type_decl.rs::sealed_local_types_in_block_and_switch_case_report_full_modifier_span` |
//! | Annotation interface constructors are rejected beside interface constructors | pure data structure or algorithm | REQ-4802 | `tests/crates/vlie-syntax-check-java-tests/src/modules/type_decl.rs::interface_and_annotation_constructors_and_annotation_method_bodies_report_exact_ranges` |
//! | Enhanced-for var declarations reject brackets after the variable name | pure data structure or algorithm | REQ-4220 | `tests/crates/vlie-syntax-check-java-tests/src/modules/var.rs::foreach_var_with_brackets_regression_and_valid_foreach` |
//! | Annotated unbounded wildcards, enclosing generic constructors, and static scope boundaries govern varargs reifiability | pure data structure or algorithm | REQ-5794 | `tests/crates/vlie-syntax-check-java-tests/src/modules/varargs.rs::type_variable_scope_stops_at_static_boundaries_and_inherits_through_inner_classes` |
//! | Reversed case default-null labels report invalid combination alongside default-label errors | pure data structure or algorithm | REQ-5387 | `tests/crates/vlie-syntax-check-java-tests/src/modules/switch.rs::invalid_case_label_combinations_and_fallthrough_suppression_rules` |
//! | Parameterized var lambda parameters classify as explicit types | pure data structure or algorithm | REQ-4166 | `tests/crates/vlie-syntax-check-java-tests/src/modules/lambda.rs::parameterized_var_classifies_as_explicit_even_at_modern_releases` |
//! | Non-poly qualifiers, switch selectors, and for-each iterables reject functional expressions | pure data structure or algorithm | REQ-5412, REQ-5413 | `tests/crates/vlie-syntax-check-java-tests/src/modules/poly_context.rs::switch_selectors_and_for_each_iterables_reject_functional_expressions` |
//! | Void is rejected in record components, type patterns, and annotated void arrays | pure data structure or algorithm | REQ-4174 | `tests/crates/vlie-syntax-check-java-tests/src/modules/statement.rs::void_not_allowed_covers_all_invalid_positions_and_stages` |
//! | Reversed case default-null order and guarded null-default labels report distinct errors | pure data structure or algorithm | REQ-4181 | `tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs::switch_rule_default_and_guard_patterns_and_order_regressions` |
//! | Anonymous class creation without arguments and qualified diamond arrays are rejected | pure data structure or algorithm | REQ-8172 | `tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs::new_expr_without_arguments_anchors_end_or_anonymous_class_body` |
//! | Unicode-escaped text block opening delimiters retain their full raw span | pure data structure or algorithm | REQ-4081 | `tests/crates/vlie-syntax-check-java-tests/src/modules/text_block.rs::unicode_escaped_opening_delimiter_keeps_exact_source_span` |
//! | All eighteen documentation comment syntax codes fire through the Java check | pure data structure or algorithm | REQ-5329 | `tests/crates/vlie-syntax-check-java-tests/src/modules/doc_comment.rs::all_eighteen_doc_syntax_codes_fire_on_minimal_inputs` |
//! | Registry checks declare unique codes, kinds, and unrelated-kind guards | pure data structure or algorithm | REQ-9420 | `tests/crates/vlie-syntax-check-java-tests/src/modules/registry.rs::all_fifty_one_checks_emit_nothing_on_unrelated_node_kinds` |
//! | Restricted var type warnings exclude type arguments from their range | pure data structure or algorithm | REQ-5262 | `tests/crates/vlie-syntax-check-java-tests/src/modules/restricted.rs::parameterized_var_type_reports_only_var_identifier_range` |
//! | Void type patterns do not trigger primitive pattern version gates | pure data structure or algorithm | REQ-5255 | `tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_dedicated.rs::primitive_patterns_preview_window_negatives_and_void_regression` |
//! | Transitive java.base gate matches only exact java.base module names | pure data structure or algorithm | REQ-5257 | `tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_features.rs::java_base_transitive_preview_window_modifiers_and_prefix_regression` |
//! | Inner class static members handle enum bodies, switch cases, qualified String constants, and preview | pure data structure or algorithm | REQ-5257 | `tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs::inner_class_static_members_preview_and_forced_preview_behavior` |
//!
//! Parser recovery and diagnostic composition are checked separately in
//! the parser test crate and Java diagnostics fixtures. The isolated
//! checks do not depend on symbol resolution or diagnostic suppression.

mod annotation_syntax;
mod control_flow;
mod dangling;
mod deprecation;
mod doc_comment;
mod label;
mod lambda;
mod lint;
mod literals;
mod method;
mod modifier;
mod params;
mod poly_context;
mod restricted;
mod statement;
mod structure;
mod switch;
mod text_block;
mod try_catch;
mod type_decl;
mod var;
mod varargs;
mod version_gates;

use std::sync::OnceLock;

use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::SyntaxCheck;
use vlie_syntax::analysis::{kind_scoped_check, kind_scoped_check_with_default_context};

/// Where a restricted identifier names or uses a type.
const RESTRICTED_NAME_SITES: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
    SyntaxKind::CLASS_TYPE,
    SyntaxKind::VAR_TYPE,
];

/// Return all built-in Java CST checks.
pub fn all_checks() -> &'static [Box<dyn SyntaxCheck>] {
    static CHECKS: OnceLock<Vec<Box<dyn SyntaxCheck>>> = OnceLock::new();
    CHECKS
        .get_or_init(|| {
            vec![
                kind_scoped_check(switch::MixedSwitchStyles, &[SyntaxKind::SWITCH_BODY]),
                kind_scoped_check_with_default_context(
                    switch::SwitchLabelStructure,
                    &[SyntaxKind::SWITCH_BODY],
                ),
                kind_scoped_check_with_default_context(
                    lambda::MixedLambdaParameterTypes,
                    &[SyntaxKind::LAMBDA_EXPR],
                ),
                kind_scoped_check(
                    poly_context::UnexpectedFunctionalExpression,
                    &[SyntaxKind::LAMBDA_EXPR, SyntaxKind::METHOD_REF_EXPR],
                ),
                kind_scoped_check(modifier::ModifierListCheck, &[SyntaxKind::MODIFIER_LIST]),
                kind_scoped_check(modifier::RedundantStrictfp, &[SyntaxKind::MODIFIER_LIST]),
                kind_scoped_check(
                    modifier::InterfaceMethodBodyCheck,
                    &[SyntaxKind::METHOD_DECL],
                ),
                kind_scoped_check(
                    modifier::ModifierOnLocalVariable,
                    &[SyntaxKind::LOCAL_VAR_DECL],
                ),
                kind_scoped_check(
                    modifier::CatchParameterWithIllegalModifier,
                    &[SyntaxKind::CATCH_CLAUSE],
                ),
                kind_scoped_check_with_default_context(
                    var::VarCheck,
                    &[SyntaxKind::VAR_TYPE, SyntaxKind::LOCAL_VAR_DECL],
                ),
                kind_scoped_check(params::VarargNotLastParameter, &[SyntaxKind::PARAM_LIST]),
                kind_scoped_check(params::MultipleVarargParameters, &[SyntaxKind::PARAM_LIST]),
                kind_scoped_check(method::MethodDeclCheck, &[SyntaxKind::METHOD_DECL]),
                kind_scoped_check(
                    control_flow::ControlFlowCheck,
                    &[
                        SyntaxKind::BREAK_STMT,
                        SyntaxKind::CONTINUE_STMT,
                        SyntaxKind::YIELD_STMT,
                        SyntaxKind::RETURN_STMT,
                    ],
                ),
                kind_scoped_check(try_catch::TryWithoutCatchFinally, &[SyntaxKind::TRY_STMT]),
                kind_scoped_check(
                    try_catch::InvalidTryResourceExpression,
                    &[SyntaxKind::RESOURCE_LIST],
                ),
                kind_scoped_check(statement::VoidNotAllowedHere, &[SyntaxKind::PRIMITIVE_TYPE]),
                kind_scoped_check_with_default_context(
                    statement::TypeDeclInStatementPosition,
                    &[
                        SyntaxKind::LOCAL_VAR_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                    ],
                ),
                kind_scoped_check(
                    deprecation::MissingDeprecatedAnnotation,
                    &[
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::ANNOTATION_DECL,
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::FIELD_DECL,
                        SyntaxKind::ENUM_CONSTANT,
                    ],
                ),
                kind_scoped_check_with_default_context(
                    restricted::RESTRICTED_BELOW_RELEASE,
                    RESTRICTED_NAME_SITES,
                ),
                kind_scoped_check_with_default_context(
                    restricted::FUTURE_RESTRICTED,
                    RESTRICTED_NAME_SITES,
                ),
                kind_scoped_check_with_default_context(
                    restricted::YieldTypeReference,
                    &[SyntaxKind::CLASS_TYPE],
                ),
                kind_scoped_check_with_default_context(
                    restricted::UnderscoreIdentifierBelowRelease9,
                    &[SyntaxKind::NAME, SyntaxKind::NAME_REF],
                ),
                kind_scoped_check_with_default_context(
                    restricted::FutureYieldStatement,
                    &[SyntaxKind::YIELD_STMT, SyntaxKind::CALL_EXPR],
                ),
                kind_scoped_check(lint::EmptyIfBody, &[SyntaxKind::IF_STMT]),
                kind_scoped_check(
                    text_block::TrailingWhitespaceInTextBlock,
                    &[SyntaxKind::LITERAL_EXPR],
                ),
                kind_scoped_check(
                    text_block::InconsistentTextBlockIndentation,
                    &[SyntaxKind::LITERAL_EXPR],
                ),
                kind_scoped_check(
                    varargs::PossibleHeapPollutionVarargs,
                    &[SyntaxKind::METHOD_DECL, SyntaxKind::CONSTRUCTOR_DECL],
                ),
                kind_scoped_check(
                    varargs::RedundantSafeVarargs,
                    &[SyntaxKind::METHOD_DECL, SyntaxKind::CONSTRUCTOR_DECL],
                ),
                kind_scoped_check(
                    varargs::SafeVarargsOnInvalidMethod,
                    &[
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::RECORD_COMPONENT,
                    ],
                ),
                kind_scoped_check(
                    annotation_syntax::AnnotatedRecordPattern,
                    &[SyntaxKind::RECORD_PATTERN],
                ),
                kind_scoped_check(
                    annotation_syntax::AnnotationInterfaceExtends,
                    &[SyntaxKind::ANNOTATION_DECL],
                ),
                kind_scoped_check(
                    annotation_syntax::DefaultValueOutsideAnnotationInterface,
                    &[SyntaxKind::METHOD_DECL],
                ),
                kind_scoped_check(dangling::DanglingDocComment, &[SyntaxKind::SOURCE_FILE]),
                kind_scoped_check(doc_comment::DocCommentSyntax, &[SyntaxKind::SOURCE_FILE]),
                kind_scoped_check(label::DuplicateLabel, &[SyntaxKind::LABELED_STMT]),
                kind_scoped_check(
                    label::UndefinedLabel,
                    &[SyntaxKind::BREAK_STMT, SyntaxKind::CONTINUE_STMT],
                ),
                kind_scoped_check(literals::IntegerOverflow, &[SyntaxKind::LITERAL_EXPR]),
                kind_scoped_check(literals::FloatRangeCheck, &[SyntaxKind::LITERAL_EXPR]),
                kind_scoped_check(
                    type_decl::TypeDeclCheck,
                    &[
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                    ],
                ),
                kind_scoped_check(
                    type_decl::TypeMemberCheck,
                    &[
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::INITIALIZER_BLOCK,
                        SyntaxKind::FIELD_DECL,
                    ],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::TextBlockCheck,
                    &[SyntaxKind::LITERAL_EXPR],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::RecordVersionCheck,
                    &[SyntaxKind::RECORD_DECL],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::SealedClassVersionCheck,
                    &[SyntaxKind::MODIFIER_LIST, SyntaxKind::PERMITS_LIST],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::SwitchExpressionVersionCheck,
                    &[SyntaxKind::SWITCH_EXPR],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::PatternMatchingVersionCheck,
                    &[
                        SyntaxKind::TYPE_PATTERN,
                        SyntaxKind::RECORD_PATTERN,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::SWITCH_RULE,
                    ],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::ModuleImportVersionCheck,
                    &[SyntaxKind::IMPORT_MODULE_DECL],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::CompactSourceFileVersionCheck,
                    &[SyntaxKind::CLASS_DECL],
                ),
                kind_scoped_check_with_default_context(
                    structure::StructureCheck,
                    &[
                        SyntaxKind::ANNOTATION,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::NEW_ARRAY_EXPR,
                        SyntaxKind::NEW_EXPR,
                        SyntaxKind::SWITCH_RULE,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::PARAM,
                        SyntaxKind::RECORD_COMPONENT,
                        SyntaxKind::LOCAL_VAR_DECL,
                        SyntaxKind::FIELD_DECL,
                        SyntaxKind::CLASS_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::RECORD_DECL,
                        SyntaxKind::ANNOTATION_DECL,
                        SyntaxKind::CLASS_TYPE,
                        SyntaxKind::TYPE_PATTERN,
                        SyntaxKind::CLASS_LITERAL_EXPR,
                        SyntaxKind::METHOD_REF_EXPR,
                        SyntaxKind::NAME_EXPR,
                        SyntaxKind::CALL_EXPR,
                        SyntaxKind::MODIFIER_LIST,
                        SyntaxKind::INITIALIZER_BLOCK,
                        SyntaxKind::SOURCE_FILE,
                    ],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::FeatureGateCheck,
                    &[
                        SyntaxKind::METHOD_DECL,
                        SyntaxKind::NEW_EXPR,
                        SyntaxKind::RESOURCE_LIST,
                        SyntaxKind::MODULE_DECL,
                        SyntaxKind::PARAM,
                        SyntaxKind::SWITCH_CASE,
                        SyntaxKind::SWITCH_RULE,
                        SyntaxKind::ENUM_DECL,
                        SyntaxKind::INTERFACE_DECL,
                        SyntaxKind::CONSTRUCTOR_DECL,
                        SyntaxKind::MODULE_DIRECTIVE,
                        SyntaxKind::CLASS_BODY,
                    ],
                ),
                kind_scoped_check_with_default_context(
                    version_gates::UnderscoreCheck,
                    &[
                        SyntaxKind::NAME,
                        SyntaxKind::NAME_REF,
                        SyntaxKind::UNNAMED_PATTERN,
                    ],
                ),
            ]
        })
        .as_slice()
}
