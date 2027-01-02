// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin typed-model diagnostic checks for opt-in usage, literals,
//! operators, receivers, tested types, and imports.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! |---|---|---|---|
//! | The level of a marker is read once across calls, bodies and files, and again after an edit | incremental recomputation | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs::a_marker_level_is_read_once_across_calls_bodies_and_files` |
//! | An edit that keeps the level of a marker checks no using file again | incremental recomputation | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs::an_edit_that_keeps_the_level_checks_no_using_file_again` |
//! | Only an edit of the marker reads its level again | incremental recomputation | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs::only_an_edit_of_the_marker_reads_its_level_again` |
//! | The names of a body share one build of the receivers around it | incremental recomputation | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::the_names_of_a_body_share_one_build_of_the_receivers_around_it` |
//! | An edit of a receiver rebuilds the receivers of its body alone | incremental recomputation | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::an_edit_of_a_receiver_rebuilds_that_of_its_body_alone` |
//! | Only an edit that can change a receiver builds it again | incremental recomputation | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::only_an_edit_that_can_change_a_receiver_builds_it_again` |
//! | Shadowing an imported name, and removing the shadow, updates the unused imports | incremental recomputation | REQ-9966 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/unused_imports_names.rs::shadowing_and_unshadowing_a_name_updates_the_report` |
//! | An edit of a literal divisor updates the division report | incremental recomputation | REQ-8911 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/literal_misuse.rs::editing_a_literal_divisor_updates_the_report` |
//! | An edit of a result type updates the operator report | incremental recomputation | REQ-6452 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::editing_a_result_type_updates_the_report` |
//! | Declaring a nested class resolves the type a test names | incremental recomputation | REQ-5851 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/tested_types.rs::declaring_the_nested_class_resolves_the_name` |
//! | An `-opt-in` option accepts only the markers it names | configuration, project-model or command-line parsing | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_options.rs::a_compiler_opt_in_option_accepts_only_the_markers_it_names` |
//! | An `-opt-in` option covers its own compilation alone | configuration, project-model or command-line parsing | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_options.rs::an_option_accepts_a_marker_in_its_own_compilation_alone` |
//! | A marker and its level are read from a class file | bytecode decoding | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_binary.rs::a_binary_marker_requires_an_opt_in_unless_its_level_is_warning` |
//! | A marker on a member of a Java class file is read | bytecode decoding | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_binary.rs::a_marked_member_of_a_java_class_file_requires_an_opt_in` |
//! | A cyclic initializer ends the walk to the written type of a local | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_receivers.rs::a_cyclic_initializer_is_no_alias` |
//! | An unresolved supertype is unknown while the classpath is incomplete | error path no source file can reach | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::an_unresolved_supertype_is_unknown_on_an_incomplete_classpath_alone` |
//! | An unresolved receiver is unknown while the classpath is incomplete | error path no source file can reach | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::an_unresolved_receiver_is_unknown_on_an_incomplete_classpath_alone` |
//! | Each Kotlin body and file check is registered once with its code | pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/registry.rs::every_check_is_registered_once_with_its_code` |
//! | A literal zero is diagnosed as a divisor of a numeric type | pure data structure or algorithm | REQ-8911 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/literal_misuse.rs::a_zero_literal_of_any_numeric_type_is_a_zero_divisor` |
//! | An open range is empty when its start reaches its end | pure data structure or algorithm | REQ-8911 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/literal_misuse.rs::an_open_range_is_empty_when_its_start_reaches_its_end` |
//! | A descending range is empty when its start is below its end | pure data structure or algorithm | REQ-8911 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/literal_misuse.rs::a_descending_range_is_empty_when_its_start_is_below_its_end` |
//! | A blank prefix diagnostic uses Kotlin whitespace semantics | pure data structure or algorithm | REQ-8911 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/literal_misuse.rs::a_margin_prefix_is_blank_by_kotlins_whitespace` |
//! | A binary convention takes one plain parameter | pure data structure or algorithm | REQ-6452 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::a_binary_convention_takes_one_plain_parameter` |
//! | A convention constrains the result type it returns | pure data structure or algorithm | REQ-6452 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::a_convention_fixes_its_result_type` |
//! | A delegate convention takes a property as its second parameter | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::a_delegate_convention_takes_a_property_second` |
//! | A property argument resolves to nullable Kotlin Any in the scope of its signature | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::a_property_argument_uses_the_class_that_any_names` |
//! | A step of an unnamed object uses its own receiver | pure data structure or algorithm | REQ-9716 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/operator_modifier.rs::a_step_of_an_anonymous_object_is_not_judged_by_the_class_around_it` |
//! | An opt-in marker must resolve to a Kotlin meta-annotation | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs::only_kotlins_meta_annotations_make_a_marker` |
//! | An explicitly written marker level is identified by its resolved entry | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_markers.rs::a_level_is_the_enum_entry_it_resolves_to` |
//! | An instance receiver determines which class markers apply | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_receivers.rs::a_member_requires_the_markers_of_the_class_it_is_called_on` |
//! | A captured alias resolves in its declaring body | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_receivers.rs::a_captured_alias_is_followed_into_the_declaring_body` |
//! | An opt-in use-site target covers only the applicable property part | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_scopes.rs::a_use_site_target_limits_an_opt_in_to_a_part_of_a_property` |
//! | A nested class named like OptIn accepts no marker | pure data structure or algorithm | REQ-6301 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/opt_in_scopes.rs::a_nested_class_named_as_the_opt_in_covers_nothing` |
//! | Only an inner class reaches the surrounding class instance | pure data structure or algorithm | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::only_an_inner_class_reaches_the_instance_around_it` |
//! | An implicit receiver with the requested member answers its name | pure data structure or algorithm | REQ-5904 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/outer_receivers.rs::an_implicit_receiver_with_the_member_answers_the_name` |
//! | A variable hides the package of its name | pure data structure or algorithm | REQ-5860 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/package_values.rs::a_variable_hides_the_package_of_its_name` |
//! | A package report follows an edit that declares the name | incremental recomputation | REQ-5860 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/package_values.rs::a_report_follows_an_edit_that_declares_the_name` |
//! | A nested type of the tested value can resolve a bare name | pure data structure or algorithm | REQ-5851 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/tested_types.rs::a_name_nested_in_the_tested_type_resolves` |
//! | Only context-sensitive resolution enables the tested-type check | pure data structure or algorithm | REQ-5851 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/tested_types.rs::the_check_runs_only_with_context_sensitive_resolution` |
//! | An import must match the complete final member segment | pure data structure or algorithm | REQ-9966 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/unused_imports_names.rs::a_member_is_imported_by_its_whole_last_segment` |
//! | A call determines which overloaded import it uses | pure data structure or algorithm | REQ-9966 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/unused_imports_names.rs::an_overload_imported_from_two_packages_is_judged_by_the_call` |
//! | An operator uses the import of the selected function | pure data structure or algorithm | REQ-9966 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/unused_imports_conventions.rs::an_operator_uses_the_function_it_calls` |
//! | An undecided convention keeps the imports it may use | pure data structure or algorithm | REQ-9966 | `tests/crates/vlie-analysis-hir-kotlin-tests/tests/it/unused_imports_conventions.rs::an_undecided_construct_keeps_the_imports_it_may_call` |

pub mod hir;

use vlie_analysis_symbols::{navigation, reference_types};
