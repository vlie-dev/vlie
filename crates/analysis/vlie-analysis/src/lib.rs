// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File and workspace analysis orchestration, diagnostic aggregation,
//! and the parallel driver with its cost ledger port.
//!
//! [`all_diagnostics`] combines the independently memoized diagnostic stages
//! for one file. [`compute_file_diagnostics`] limits composition to the stages
//! available during startup and under per-file parse caps.
//! It unifies the two emission backends described in the diagnostic reference:
//!
//! - **model by-products** — `lexer` / `parser` / `syntax-analysis`
//!   ([`vlie_parse_queries`]), name resolution ([`vlie_name_resolution::resolution_diagnostics`]),
//!   and type inference ([`vlie_inference_bodies::type_diagnostics`]);
//! - **analyses** — the flow analysis
//!   ([`vlie_cfg_queries::file_flow_diagnostics`]), the semantic analysis
//!   ([`semantic::semantic_diagnostics`]), and the HIR analysis
//!   ([`hir::hir_diagnostics`]).
//!
//! The composition applies source suppression (`@SuppressWarnings`,
//! `@Suppress`, `// noinspection`), which every consumer reads alike.
//! Severity resolution isn't part of it: consumers apply
//! `DiagnosticsConfig::resolve_severity` on top. Whether a configurable check
//! runs at all is decided earlier, by the stage that owns it, through
//! [`vlie_salsa::check_enabled`].
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Schema identity survives file renumbering and preserves the call and column order. | pure data structure or algorithm | REQ-8538 | `tests/crates/vlie-analysis-tests/tests/incremental_property/render.rs::schema_identity_uses_file_path_call_and_ordered_columns` |
//! | A relocated JVM accessor or backing field resolves to the same property slot. | bytecode decoding | — | `tests/crates/vlie-analysis-tests/tests/it/symbol_spelling.rs::property_of_resolves_relocated_property_accessors_and_field` |
//! | A named argument takes one indexed lookup per label. | property over generated input | REQ-9929 | `tests/crates/vlie-analysis-tests/tests/it/named_argument_lookup_work.rs::named_arguments_probe_each_label_once` |
//! | A completed type shared across expressions is traversed once per file. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/completed_class_file_accumulator.rs::completed_classes_expand_shared_expression_types_once_per_file` |
//! | Live findings supersede captured answers in the same module and processor scope. | configuration, project-model or command-line parsing | REQ-6938 | `tests/crates/vlie-analysis-tests/tests/it/compilation_finding_merge.rs::captured_answers_respect_module_and_processor_scope` |
//! | An earlier source-path miss removes only matching classes. | configuration, project-model or command-line parsing | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/source_path_diagnostics.rs::earlier_source_path_misses_remove_only_the_shared_classes` |
//! | A quoted KDoc link follows edits of its imported target. | incremental recomputation | REQ-9843 | `tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs::quoted_kdoc_tracks_import_and_declaration_edits` |
//! | Malformed links leave adjacent targets intact. | property over generated input | REQ-9843 | `tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs::malformed_kdoc_links_leave_the_next_target_intact` |
//! | Explicit KDoc signatures select the corresponding member and top-level overload. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs::explicit_kdoc_signatures_select_members_and_top_level_overloads` |
//! | Java documentation signatures select the written overload. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs::explicit_java_documentation_signatures_select_the_written_overload` |
//! | Qualified KDoc parameter names resolve in the declaration and comment scopes. | a pure data structure or algorithm | REQ-9843 | `tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs::qualified_kdoc_parameter_types_use_each_declarations_imports` |
//! | Marker levels are shared across bodies and invalidated by edits. | incremental recomputation | REQ-6301 | `tests/crates/vlie-analysis-tests/tests/it/optin_marker_resolution.rs::marker_level_is_shared_across_calls_and_follows_edits` |
//! | Sibling lambda checks share the body's enclosing receivers. | property over generated input | REQ-5904 | `tests/crates/vlie-analysis-tests/tests/it/outer_receiver_work.rs::unknown_call_sibling_lambdas_suppress_outer_receiver_linearly` |
//! | Receiver lookup uses the scopes supplied with the body. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/hir_context_api.rs::implicit_receivers_follow_the_supplied_body_scopes` |
//! | Escaped package names follow changes to Kotlin and Java visibility. | incremental recomputation | REQ-1330 | `tests/crates/vlie-analysis-tests/tests/it/navigation_qualified.rs::quoted_package_tracks_callable_and_type_edits_in_both_languages` |
//! | Class-name operands preserve identifier and owner boundaries. | configuration, project-model or command-line parsing | REQ-6945 | `tests/crates/vlie-analysis-tests/tests/it/annotation_processor_contract.rs::operands_keep_binary_and_canonical_owner_prefixes` |
//! | Once all answers are known, later processors are never read. | pure data structure or algorithm | REQ-6943 | `tests/crates/vlie-analysis-tests/tests/it/annotation_processor_contract.rs::a_decided_round_never_loads_another_processor` |
//! | Processor patterns and unmatched options retain first occurrence order. | pure data structure or algorithm | REQ-6943 | `tests/crates/vlie-analysis-tests/tests/it/annotation_processor_contract.rs::supported_strings_and_unmatched_options_keep_first_occurrence_order` |
//! | Anonymous sites share a single index and the correct creating expression. | property over generated input | — | `tests/crates/vlie-analysis-tests/tests/it/java_anonymous_context.rs::anonymous_creations_are_indexed_once_per_context` |
//! | Bound cycles exclude tails and visit each parameter once. | pure data structure or algorithm | REQ-6009 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_bound_graph.rs::kotlin_bound_walk_visits_each_parameter_once` |
//! | Generated data members follow their own override edges. | pure data structure or algorithm | REQ-6283 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_inherited_member_work.rs::generated_members_scan_inherited_methods_once` |
//! | Super call default lookup groups each overload once. | pure data structure or algorithm | REQ-6212 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_super_call_work.rs::super_defaults_bucket_each_candidate_once` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/it/java_nullability.rs::explicit_unknown_nullability_overrides_source_parameter_defaults` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/diagnostics/kotlin/12-nullability/` |
//! | Preview gates and lint follow the compiling JDK, including an older target. | configuration, project-model or command-line parsing | REQ-6224 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs::primitive_preview_gates_follow_compiling_jdk` |
//! | A suppression follows an edit of the constant that names it in another file. | incremental recomputation | REQ-1039 | `tests/crates/vlie-analysis-tests/tests/it/source_annotation_suppressions.rs::a_constant_edited_in_another_file_changes_what_an_annotation_names` |
//! | A Kotlin `super` ambiguity follows an override edited into another file. | incremental recomputation | REQ-5903 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_receiver_diagnostics.rs::super_call_ambiguity_follows_an_override_edited_into_another_file` |
//! | A check of implicit receivers reads the inference result its pass holds and infers no body again. | incremental recomputation | — | `tests/crates/vlie-analysis-tests/tests/it/analysis_hir_registry.rs::a_check_of_implicit_receivers_infers_no_body_again` |
//! | A diagnostic-stage query revalidates the shared reference index of another file after editing it. | incremental recomputation | REQ-9204 | `tests/crates/vlie-analysis-tests/tests/it/reference_index_incremental.rs::diagnostic_stage_reads_and_revalidates_another_files_index` |
//! | Shared driver workers keep the Java and Kotlin gold diagnostics and report order. | concurrency or cancellation | REQ-9893 | `tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs::shared_workers_preserve_gold_diagnostics` |
//! | Platform advisories follow archive and workspace membership changes. | incremental recomputation | REQ-7514 | `tests/crates/vlie-analysis-tests/tests/it/configuration_diagnostics.rs::platform_faults_follow_archives_and_workspace_membership` |
//! | A root advisory is shown on the module whose descriptor the root holds, also after a Windows verbatim prefix. | a pure data structure or algorithm | REQ-7514 | `tests/crates/vlie-analysis-tests/tests/it/configuration_diagnostics.rs::a_root_advisory_names_the_module_of_its_descriptor` |
//! | Root advisory counts follow changes to classpath completeness. | incremental recomputation | REQ-7514 | `tests/crates/vlie-analysis-tests/tests/it/configuration_diagnostics.rs::root_counts_follow_membership_and_completeness` |
//! | A saturated parse limits composition to syntax diagnostics. | property over generated input | REQ-8742 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs::saturated_parse_caps_diagnostics` |
//! | A slow parse caps composition across memo hits and rebuilds until the text changes. | incremental recomputation | REQ-8742 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_availability_contract.rs::slow_parse_caps_only_untracked_composition` |
//! | A slow parse during planning prevents body forcing and caps collection. | pure data structure or algorithm | REQ-8742 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs::slow_parse_in_planning_stays_capped_in_collection` |
//! | A capped first file cannot suppress a later source-path miss. | property over generated input | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs::a_capped_first_file_does_not_hide_a_source_path_miss` |
//! | Successful diagnostic stages survive a stage panic. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs::diagnostic_stage_panic_keeps_other_stages` |
//! | A request cancelled before a costed batch starts ends it as cancelled. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs::a_costed_batch_cancelled_before_its_first_unit_ends_as_cancelled` |
//! | The first surface that names a job count decides it. | configuration, project-model or command-line parsing | REQ-3205 | `tests/crates/vlie-analysis-tests/tests/it/driver_jobs_resolution.rs::the_first_surface_that_names_a_job_count_decides_it` |
//! | Cancelling the caller's handle stops every worker of a batch. | concurrency or cancellation | REQ-0788 | `tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs::cancelling_the_callers_handle_stops_every_worker` |
//! | Cancellation in a diagnostic stage aborts the unit. | concurrency or cancellation | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs::diagnostic_stage_cancellation_abandons_the_unit` |
//! | A preparatory panic permits diagnostic collection and marks the report partial. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs::a_one_time_panic_is_reported_even_when_a_retry_would_succeed` |
//! | Collected findings survive a panic in diagnostic post-processing. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs::diagnostic_post_processing_panic_keeps_collected_findings` |
//! | Every failed stage remains visible alongside a source error at the same position. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_failures.rs::multiple_stage_errors_survive_suppression_and_a_shared_source_error_position` |
//! | Both analysis pool schedules carry the caller's tracing context to worker events. | concurrency or cancellation | REQ-8875 | `tests/it/jobs_invariance.rs::analysis_workers_inherit_the_callers_tracing_context` |
//! | Oversized and 2^30-shared Kotlin typealias expansions recover with zero spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_typealias_recovery.rs::oversized_and_exponential_typealiases_emit_no_spurious_diagnostics` |
//! | Deeply nested use-site Kotlin typealias applications stay bounded in inference and emit no spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_typealias_recovery.rs::nested_use_site_typealias_application_is_bounded` |
//! | Shared scheduler workers enter the coordinator's tracing span. | concurrency or cancellation | REQ-8875 | `tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs::shared_pass_uses_exactly_the_session_jobs` |
//! | Class output directory containment normalizes dot/parent segments and roots and enforces path boundaries. | pure data structure or algorithm | REQ-6836 | `tests/crates/vlie-analysis-tests/tests/it/module_source_paths.rs::path_under_dir_normalizes_dot_parent_and_root_paths` |
//! | A compilation's class output directory exempts only files in that compilation from J25047. | pure data structure or algorithm | REQ-6836 | `tests/crates/vlie-analysis-tests/tests/it/module_placement.rs::file_not_on_source_path_isolates_class_output_dir_across_compilations` |
//! | Mutating a compilation's class output directory recomputes J25047. | incremental recomputation | REQ-6836 | `tests/crates/vlie-analysis-tests/tests/it/module_placement.rs::file_not_on_source_path_recomputes_when_class_output_dir_changes` |
//! | Each Kotlin semantic diagnostic code has a single registry owner. | pure data structure or algorithm | REQ-7752 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs::kotlin_semantic_codes_have_unique_owners` |
//! | Companion receiver resolution emits exactly one specific diagnostic and respects shadowing. | pure data structure or algorithm | REQ-6015 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs::companion_receiver_diagnostics_share_classifier_resolution` |
//! | Constructor graph traversal marks all chains reaching a cycle and handles long chains. | property over generated input | REQ-6752 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_constructor_delegation_graph.rs::constructor_delegation_long_chains_and_cycles` |
//! | Indexed package collision results equal the pairwise visibility and modifier rules. | property over generated input | REQ-5801, REQ-5802 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_package_collisions.rs::package_collision_counts_match_pairwise_visibility_and_modifiers` |
//! | Package collision slices have deterministic order. | pure data structure or algorithm | REQ-5802 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_package_collisions.rs::package_collision_order_is_independent_of_bucket_iteration` |
//! | Package-level Kotlin top-level redeclarations recompute on top-level edits and backdate on body edits. | incremental recomputation | REQ-5802 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_package_collisions.rs::package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit` |
//! | Nested Kotlin class primary constructor parameters shadow outer instance members in property delegate expressions and recompute on parameter edits. | incremental recomputation | REQ-5904 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_outer_receiver_diagnostics.rs::nested_constructor_param_in_delegate_recomputes_on_param_edit` |
//! | A compiler `-opt-in` option accepts exactly the markers it names. | configuration, project-model or command-line parsing | REQ-6301 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_opt_in.rs::a_compiler_opt_in_option_accepts_only_the_markers_it_names` |
//! | A library class's member signatures, bounds, delegates and low priority are read from its metadata as from its source. | bytecode decoding | REQ-9433 | `tests/it/member_signatures.rs::a_library_member_is_matched_by_its_metadata_signature` |
//! | Descriptor edits reexecute only module checks whose graph projection changes. | incremental recomputation | REQ-9422 | `tests/crates/vlie-analysis-tests/tests/it/module_graph_incremental.rs::a_descriptor_edit_recomputes_only_the_files_that_read_it` |
//! | Exported API type qualifiers tolerate deeply nested syntax. | property over generated input | REQ-9889 | `tests/crates/vlie-analysis-tests/tests/it/module_exported_type_syntax.rs::deep_class_type_qualifiers_use_a_worklist` |
//! | Exported API nested type arguments preserve diagnostic order on a small stack. | property over generated input | REQ-9889 | `tests/crates/vlie-analysis-tests/tests/it/module_exported_type_syntax.rs::deep_nested_type_arguments_preserve_emission_order` |
//! | Compilation findings preserve the maximum multiplicity across groups and discovery order. | pure data structure or algorithm | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/it/compilation_finding_merge.rs::merge_findings_preserves_multiset_maximum_and_discovery_order` |
//! | Rendered declarations preserve identity across databases. | pure data structure or algorithm | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/incremental_property/render.rs::rendered_declarations_preserve_identity_across_databases` |
//! | Incremental observations include parameterized supertype arguments. | incremental recomputation | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/incremental_property/single_file.rs::rendered_parameterized_supertypes_preserve_arguments` |
//! | Type variable bound walks inspect each edge once even on a long path to a cycle. | a pure data structure or algorithm | REQ-4750 | `tests/crates/vlie-analysis-tests/tests/it/java_bound_graph.rs::bound_cycle_walk_visits_each_edge_once` |
//! | A serializable superclass cycle visits each owner at most once. | a pure data structure or algorithm | REQ-5690 | `tests/crates/vlie-analysis-tests/tests/it/serial_superclass_chain.rs::serial_superclass_cycles_stop_before_revisiting_an_owner` |
//! | A chain of additions reads each operand once in the search for strings that are too long. | a pure data structure or algorithm | REQ-6806, REQ-6807 | `tests/crates/vlie-analysis-tests/tests/it/constant_pool_string_limits.rs::a_chain_of_additions_reads_each_operand_once` |
//! | A constant string whose length saturates overflows the recipe of its concatenation. | a pure data structure or algorithm | REQ-6807 | `tests/crates/vlie-analysis-tests/tests/it/constant_pool_string_limits.rs::a_string_of_saturated_length_overflows_its_recipe` |

pub mod composition;
pub mod driver;
pub mod hir;
pub mod semantic;

/// Name-spelling rules across Java and Kotlin, including the reference-backed
/// [`crate::spelling::use_site`] query.
pub mod spelling {
    pub use vlie_analysis_references::references::use_site;
    pub use vlie_analysis_symbols::spelling::*;
}

pub use vlie_analysis_compilation::class_files;
pub use vlie_analysis_compilation::compilation;
pub use vlie_analysis_compilation::configuration;
pub use vlie_analysis_compilation::external;
pub use vlie_analysis_compilation::processing;
pub use vlie_analysis_documentation::documentation;
pub use vlie_analysis_modules::module_graph;
pub use vlie_analysis_references::references;
pub use vlie_analysis_symbols::{
    argument_labels, body_classes, callables, counters, kotlin_stdlib, navigation, reference_types,
    symbol, views,
};

pub use vlie_analysis_suppression::suppression;

pub use class_files::{CompletedClassFiles, class_file_diagnostics, class_files_completed};
pub use compilation::{
    CompilationDiagnostic, add_finding, compilation_diagnostics, options_module, werror_diagnostic,
};
pub use composition::{
    all_diagnostics, compute_file_diagnostics, has_source_path_miss, unresolved_name_diagnostics,
};
pub use configuration::configuration_diagnostics;
pub use driver::{
    BatchResult, COST_FORMAT_VERSION, CostKey, CostLedger, DriverError, DriverEvent, ForcingTotals,
    Jobs, JobsSource, PHASE_TARGET, Resumed, Schedule, UnitReport, diagnostics_for,
    diagnostics_for_costed, diagnostics_for_streaming, diagnostics_for_streaming_at,
    diagnostics_resuming, forcing_totals, order_by_cost, resolve_jobs, warm_shared_queries,
};
pub use hir::{
    HirCheck, HirContext, HirFileCheck, HirVisitor, builtin_hir_checks, builtin_hir_file_checks,
    hir_diagnostics,
};
pub use module_graph::{ModuleGraph, module_diagnostics};
pub use semantic::{SemanticCheck, SemanticContext, builtin_semantic_checks, semantic_diagnostics};

pub use vlie_analysis_symbols::is_test_source;
pub use vlie_diagnostics::DiagnosticReport;

use vlie_salsa::Db;

/// Size every crate's memo capacities for `budget`.
///
/// One call site for the whole pipeline, so a consumer does not have to know
/// which crates hold LRU-capped queries. See [`vlie_core::MemoBudget`] for
/// what the numbers mean and why the pool term is sized the way it is.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        vlie_analysis_symbols::set_memo_capacity(db, cap);
        vlie_analysis_suppression::suppression::set_memo_capacity(db, cap);
        vlie_analysis_references::references::set_memo_capacity(db, cap);
        vlie_analysis_documentation::documentation::java::set_memo_capacity(db, cap);
        vlie_analysis_compilation::class_files::set_memo_capacity(db, cap);
        vlie_analysis_modules::module_graph::set_memo_capacity(db, cap);
        semantic::set_memo_capacity(db, cap);
        hir::set_memo_capacity(db, cap);
    }
    vlie_parse_queries::queries::set_memo_capacity(db, budget);
    vlie_library_index::set_memo_capacity(db, budget);
    vlie_item_tree::queries::set_memo_capacity(db, budget);
    vlie_name_resolution::set_memo_capacity(db, budget);
    vlie_name_completion::visible_names::set_memo_capacity(db, budget);
    vlie_hir_queries::set_memo_capacity(db, budget);
    vlie_inference_bodies::set_memo_capacity(db, budget);
    vlie_cfg_queries::set_memo_capacity(db, budget);
}
