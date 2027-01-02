// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation configuration, class-file availability, annotation
//! processing, and extension failures.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | `class_files_completed` follows the text, the class path and the compilation of a file. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_closure.rs::the_completed_classes_follow_the_text_the_class_path_and_the_compilation` |
//! | `source_class_notes` runs again only after an edit its annotations depend on. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::notes_are_read_again_only_after_an_edit_they_depend_on` |
//! | `compilation_diagnostics` follows the level, the options, the membership and the files, each on its own, and no class's text. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/option_groups.rs::the_answer_follows_each_input_it_reads` |
//! | `configuration_diagnostics` follows the completeness, the roots, the class path and the files, and no text. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/configuration_diagnostics.rs::the_advisories_follow_each_input_they_read` |
//! | `file_diagnostics` follows the file's text and the capture. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs::a_files_findings_follow_its_text_and_the_capture` |
//! | Whether a descriptor has a syntax error is asked again only after an edit of that descriptor. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs::an_edit_of_a_descriptor_recomputes_the_checks_when_it_parses_or_not` |
//! | A type many expressions of a file share is expanded once. | pure data structure or algorithm | REQ-7420 | `tests/crates/vlie-analysis-compilation-tests/tests/it/completed_class_file_accumulator.rs::a_node_many_roots_share_is_expanded_once` |
//! | Merged records don't depend on the order they are merged in. | pure data structure or algorithm | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/completed_class_file_accumulator.rs::merging_replaces_the_records_of_files_both_hold_in_any_order` |
//! | A partial or capped report leaves no record of its file. | pure data structure or algorithm | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/completed_class_file_accumulator.rs::only_a_complete_report_is_recorded` |
//! | A deeply nested type is walked to its end. | pure data structure or algorithm | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_closure.rs::a_deeply_nested_type_is_walked_to_its_end` |
//! | A deeply nested annotation is read to its last constant. | pure data structure or algorithm | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::a_deeply_nested_annotation_is_read_to_its_last_constant` |
//! | The constants a source class names are in the order its class file holds them. | bytecode decoding | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::constants_are_in_the_order_the_class_file_holds_them` |
//! | Single static Java imports select the enum member ahead of on-demand imports. | port contract or isolated crate boundary | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::a_java_single_static_import_precedes_an_on_demand_import` |
//! | Kotlin enum aliases select the actual enum member ahead of on-demand imports. | port contract or isolated crate boundary | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::a_kotlin_import_brings_in_a_constant_under_its_own_name_or_an_alias` |
//! | The declaring class resolves the standard retention annotation and enum value, including aliases and namesakes. | port contract or isolated crate boundary | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_annotations.rs::source_retention_resolves_standard_annotation_and_enum_identity` |
//! | A class file one version past the compiling JDK is reported, and no older or newer one. | bytecode decoding | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs::a_class_file_one_version_past_the_compiling_jdk_is_reported` |
//! | Replacing a binary archive's content identity rechecks its completed class file findings. | incremental recomputation | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs::replacing_an_archive_snapshot_rechecks_completed_class_files` |
//! | The first look for a missing enum class gives the reason and no later one does. | bytecode decoding | REQ-6968 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_file_findings.rs::a_missing_enum_class_gives_its_reason_once_per_compilation` |
//! | A compilation reads the class files of its own class path by its own JDK. | configuration, project-model or command-line parsing | REQ-9473 | `tests/crates/vlie-analysis-compilation-tests/tests/it/class_files_by_compilation.rs::each_compilation_is_read_by_the_jdk_that_compiles_it` |
//! | A named processor is one javac can load and create. | bytecode decoding | REQ-6935 | `tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs::a_named_processor_must_be_a_processor_javac_can_create` |
//! | A service file's provider is rejected with the loader's reason. | bytecode decoding | REQ-6952 | `tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs::a_service_files_provider_is_rejected_with_the_loaders_reason` |
//! | Each compilation reads its own ordered service providers through the archive service reader, with one occurrence per provider. | port contract or isolated crate boundary | REQ-6952 | `tests/crates/vlie-analysis-compilation-tests/tests/it/annotation_processor_contract.rs::a_compilation_finds_the_providers_its_own_class_path_lists` |
//! | A cycle of superclasses ends the walk. | error path that no source file can reach | REQ-6938 | `tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs::a_cycle_of_superclasses_ends_the_walk` |
//! | The supertypes many interfaces share are read once. | pure data structure or algorithm | REQ-6935 | `tests/crates/vlie-analysis-compilation-tests/tests/it/annotation_processor_contract.rs::shared_supertypes_are_read_once` |
//! | A plugin is found by the constant name its class file gives. | bytecode decoding | REQ-6927 | `tests/crates/vlie-analysis-compilation-tests/tests/it/processor_discovery.rs::a_plugin_no_provider_answers_to_is_reported` |
//! | A compilation compiles with its own options, else its module's, else the default ones. | configuration, project-model or command-line parsing | REQ-6956 | `tests/crates/vlie-analysis-compilation-tests/tests/it/option_groups.rs::the_nearest_options_of_a_compilation_are_checked` |
//! | The last value of an option that takes one decides. | configuration, project-model or command-line parsing | REQ-6956 | `tests/crates/vlie-analysis-compilation-tests/tests/it/option_precedence.rs::the_last_value_of_an_option_that_takes_one_decides` |
//! | A target below the source level stops every later option check. | configuration, project-model or command-line parsing | REQ-6954 | `tests/crates/vlie-analysis-compilation-tests/tests/it/option_diagnostics.rs::a_target_below_the_source_level_stops_every_later_check` |
//! | Each release of one set of options reads its own JDK's modules. | configuration, project-model or command-line parsing | REQ-6956 | `tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs::each_release_of_one_option_set_reads_its_own_jdk_modules` |
//! | An option that names a module the compilation doesn't resolve is reported. | configuration, project-model or command-line parsing | REQ-6924 | `tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs::a_system_module_a_named_module_does_not_require_is_not_resolved` |
//! | An absent module a limit or root names is an error, once. | configuration, project-model or command-line parsing | REQ-6924 | `tests/crates/vlie-analysis-compilation-tests/tests/it/module_option_diagnostics.rs::an_absent_module_a_limit_or_root_names_is_an_error` |
//! | A model with names nothing else knows reports nothing. | error path that no source file can reach | REQ-6956 | `tests/crates/vlie-analysis-compilation-tests/tests/it/option_groups.rs::a_model_with_dangling_names_reports_nothing_wrong` |
//! | Merged findings keep the most severe level and the order of discovery. | pure data structure or algorithm | REQ-6956 | `tests/crates/vlie-analysis-compilation-tests/tests/it/compilation_finding_merge.rs::merge_findings_preserves_multiset_maximum_and_discovery_order` |
//! | A captured position within a surrogate pair is at its character. | pure data structure or algorithm | REQ-6932 | `tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs::an_index_within_a_surrogate_pair_is_at_its_character` |
//! | A captured column is counted as its producer counts it. | pure data structure or algorithm | REQ-6932 | `tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs::each_compiler_counts_the_columns_of_one_line_its_own_way` |
//! | A captured entry of another file, key or text is dropped. | error path that no source file can reach | REQ-6932 | `tests/crates/vlie-analysis-compilation-tests/tests/it/captured_diagnostics.rs::an_entry_of_another_file_key_or_text_is_dropped` |
//! | A report about a record component counts that component's annotations. | error path that no source file can reach | REQ-1487 | `tests/crates/vlie-analysis-compilation-tests/tests/it/extension_reports.rs::a_report_about_a_record_component_is_at_that_component` |
//! | A failed plugin is reported at its class and leaves every other result. | error path that no source file can reach | REQ-8814 | `tests/crates/vlie-analysis-compilation-tests/tests/it/extensions.rs::a_failing_extension_reports_at_its_class_and_nothing_else_changes` |
//! | Extension host failures, errors, and warnings are mapped and filtered at their own diagnostic levels. | port contract or isolated crate boundary | REQ-1487, REQ-1488 | `tests/crates/vlie-analysis-compilation-tests/tests/it/extension_reports.rs::errors_and_warnings_are_reported_at_their_own_levels` |

pub mod class_files;
pub mod compilation;
pub mod configuration;
pub mod external;
pub mod processing;

pub use compilation::{CompilationDiagnostic, options_module};
pub use configuration::configuration_diagnostics;

pub mod extensions;
