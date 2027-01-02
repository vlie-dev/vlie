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
//! | Schema identity survives file renumbering and preserves the call and column order. | pure data structure or algorithm | REQ-8538 | `tests/crates/vlie-analysis-tests/tests/it/declaration_rendering.rs::schema_identity_uses_file_path_call_and_ordered_columns` |
//! | A relocated JVM accessor or backing field resolves to the same property slot. | bytecode decoding | — | `tests/crates/vlie-analysis-tests/tests/it/symbol_spelling.rs::property_of_resolves_relocated_property_accessors_and_field` |
//! | A named argument takes one indexed lookup per label. | property over generated input | REQ-9929 | `tests/crates/vlie-analysis-tests/tests/it/named_argument_lookup_work.rs::named_arguments_probe_each_label_once` |
//! | An earlier source-path miss removes only matching classes. | configuration, project-model or command-line parsing | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/source_path_diagnostics.rs::earlier_source_path_misses_remove_only_the_shared_classes` |
//! | Escaped package names follow changes to Kotlin and Java visibility. | incremental recomputation | REQ-1330 | `tests/crates/vlie-analysis-tests/tests/it/navigation_qualified.rs::quoted_package_tracks_callable_and_type_edits_in_both_languages` |
//! | Anonymous sites share a single index and the correct creating expression. | property over generated input | — | `tests/crates/vlie-analysis-tests/tests/it/java_anonymous_context.rs::anonymous_creations_are_indexed_once_per_context` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/it/java_nullability.rs::explicit_unknown_nullability_overrides_source_parameter_defaults` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/diagnostics/kotlin/12-nullability/` |
//! | Preview gates and lint follow the compiling JDK, including an older target. | configuration, project-model or command-line parsing | REQ-6224 | `tests/crates/vlie-analysis-tests/tests/it/diagnostic_composition.rs::primitive_preview_gates_follow_compiling_jdk` |
//! | A suppression follows an edit of the constant that names it in another file. | incremental recomputation | REQ-1039 | `tests/crates/vlie-analysis-tests/tests/it/source_annotation_suppressions.rs::a_constant_edited_in_another_file_changes_what_an_annotation_names` |
//! | A check of implicit receivers reads the inference result its pass holds and infers no body again. | incremental recomputation | — | `tests/crates/vlie-analysis-tests/tests/it/analysis_hir_registry.rs::a_check_of_implicit_receivers_infers_no_body_again` |
//! | A diagnostic-stage query revalidates the shared reference index of another file after editing it. | incremental recomputation | REQ-9204 | `tests/crates/vlie-analysis-tests/tests/it/reference_index_incremental.rs::diagnostic_stage_reads_and_revalidates_another_files_index` |
//! | Shared driver workers keep the Java and Kotlin diagnostics and the report order. | concurrency or cancellation | REQ-9893 | `tests/crates/vlie-analysis-tests/tests/it/driver_shared_pool.rs::a_shared_pass_reports_what_a_serial_one_does` |
//! | Shared-worker scheduling preserves complete Java and Kotlin gold diagnostics and returns its batch permits. | concurrency or cancellation | REQ-9893 | `tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs::shared_workers_preserve_gold_diagnostics` |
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
//! | Both analysis pool schedules carry the caller's tracing context to worker events. | concurrency or cancellation | REQ-8875 | `tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs::analysis_workers_inherit_the_callers_tracing_context` |
//! | Oversized and 2^30-shared Kotlin typealias expansions recover with zero spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_typealias_recovery.rs::oversized_and_exponential_typealiases_emit_no_spurious_diagnostics` |
//! | Deeply nested use-site Kotlin typealias applications stay bounded in inference and emit no spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_typealias_recovery.rs::nested_use_site_typealias_application_is_bounded` |
//! | Shared scheduler workers enter the coordinator's tracing span. | concurrency or cancellation | REQ-8875 | `tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs::shared_pass_uses_exactly_the_session_jobs` |
//! | No two checks of the Kotlin semantic registry share a code. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs::kotlin_semantic_codes_have_unique_owners` |
//! | Companion receiver resolution emits exactly one specific diagnostic and respects shadowing. | pure data structure or algorithm | REQ-6015 | `tests/crates/vlie-analysis-tests/tests/it/kotlin_semantic_registry.rs::companion_receiver_diagnostics_share_classifier_resolution` |
//! | A library class's member signatures, bounds, delegates and low priority are read from its metadata as from its source. | bytecode decoding | REQ-9433 | `tests/it/member_signatures.rs::a_library_member_is_matched_by_its_metadata_signature` |
//! | Rendered declarations preserve identity across databases. | pure data structure or algorithm | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/it/declaration_rendering.rs::rendered_declarations_preserve_identity_across_databases` |
//! | Incremental observations include parameterized supertype arguments. | incremental recomputation | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/incremental_property/single_file.rs::rendered_parameterized_supertypes_preserve_arguments` |
//! | Type variable bound walks inspect each edge once even on a long path to a cycle. | a pure data structure or algorithm | REQ-4750 | `tests/crates/vlie-analysis-tests/tests/it/java_bound_graph.rs::bound_cycle_walk_visits_each_edge_once` |
//! | A serializable superclass cycle visits each owner at most once. | a pure data structure or algorithm | REQ-5690 | `tests/crates/vlie-analysis-tests/tests/it/serial_superclass_chain.rs::serial_superclass_cycles_stop_before_revisiting_an_owner` |
//! | A chain of additions reads each operand once in the search for strings that are too long. | a pure data structure or algorithm | REQ-6806, REQ-6807 | `tests/crates/vlie-analysis-tests/tests/it/constant_pool_string_limits.rs::a_chain_of_additions_reads_each_operand_once` |
//! | A constant string whose length saturates overflows the recipe of its concatenation. | a pure data structure or algorithm | REQ-6807 | `tests/crates/vlie-analysis-tests/tests/it/constant_pool_string_limits.rs::a_string_of_saturated_length_overflows_its_recipe` |
//! | A level runs the stages it makes available and lists their findings by position. | pure data structure or algorithm | REQ-1270 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::a_level_runs_the_stages_it_makes_available` |
//! | Findings of one range keep the order of the stages. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::findings_of_one_range_keep_the_order_of_the_stages` |
//! | A file javac only reads from the source path reports nothing of its own. | configuration, project-model or command-line parsing | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::a_source_path_file_reports_nothing` |
//! | A saturated parse is a cap only where more than syntax was asked for. | pure data structure or algorithm | REQ-8742 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::a_saturated_parse_caps_what_asks_for_more_than_syntax` |
//! | A panic of the parse leaves the other stages at the requested level. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::a_panicking_parse_leaves_the_stages_of_the_requested_level` |
//! | An incomplete or absent classpath withholds what only it could prove. | configuration, project-model or command-line parsing | REQ-1113, REQ-1114 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::an_unknown_classpath_withholds_what_only_it_could_prove` |
//! | A code of the other language is an internal error that keeps the other findings. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::a_code_of_the_other_language_is_an_internal_error` |
//! | Unresolved names are answered whatever the classpath holds. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-analysis-tests/tests/it/composition_filters.rs::unresolved_names_are_answered_whatever_the_classpath` |
//! | The earlier stage keeps its error at a position. | pure data structure or algorithm | REQ-1272 | `tests/crates/vlie-analysis-tests/tests/it/javac_report_rules.rs::the_earlier_stage_keeps_its_error_at_a_position` |
//! | A check made before attribution yields only to the parse. | pure data structure or algorithm | REQ-1272 | `tests/crates/vlie-analysis-tests/tests/it/javac_report_rules.rs::a_check_before_attribution_yields_only_to_the_parse` |
//! | A syntax error is kept only past the mark of the last one. | pure data structure or algorithm | REQ-9787 | `tests/crates/vlie-analysis-tests/tests/it/javac_report_rules.rs::a_syntax_error_is_kept_only_past_the_mark` |
//! | A feature the release lacks is reported at its first use. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/javac_report_rules.rs::a_missing_feature_is_reported_at_its_first_use` |
//! | A declaration reports a source-path miss before any body does. | configuration, project-model or command-line parsing | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/source_path_miss_rules.rs::a_declaration_reports_a_miss_before_any_body` |
//! | No stage runs to ask a file that reports no source-path miss for one. | pure data structure or algorithm | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/source_path_miss_rules.rs::no_stage_runs_to_ask_a_file_that_reports_no_miss` |
//! | An edit of an earlier file moves its source-path misses, and no other edit reads it again. | incremental recomputation | REQ-5624 | `tests/crates/vlie-analysis-tests/tests/it/source_path_miss_rules.rs::an_edit_of_an_earlier_file_moves_its_misses` |
//! | The semantic and HIR queries run again when what their file reads changes. | incremental recomputation | — | `tests/crates/vlie-analysis-tests/tests/it/file_query_memos.rs::a_file_is_checked_again_when_what_it_reads_changes` |
//! | A memo budget decides how many files keep their semantic and HIR results. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/file_query_memos.rs::a_budget_decides_how_many_files_stay_checked` |
//! | Checks share only the codes that the test lists. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/check_registries.rs::checks_share_only_the_codes_that_are_listed` |
//! | The analysis names the source of its job count. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-analysis-tests/tests/it/driver_schedule_rules.rs::a_source_is_named_with_its_count` |
//! | An unseen item is priced within the limits of the scale. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/driver_cost_rules.rs::an_unseen_item_is_priced_within_its_limits` |
//! | The queries every unit reads run once. | incremental recomputation | REQ-7418 | `tests/crates/vlie-analysis-tests/tests/it/driver_cost_rules.rs::the_shared_queries_run_once` |
//! | An empty batch runs no query and leaves the ledger alone. | pure data structure or algorithm | — | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::an_empty_batch_runs_nothing` |
//! | Rounds follow until one loses no unit or no snapshot is wanted. | concurrency or cancellation | REQ-9887 | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::rounds_follow_until_one_is_clean_or_unwanted` |
//! | A failed item ends a pass after an ordered prefix. | concurrency or cancellation | REQ-9893 | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::a_failed_item_ends_the_pass_after_a_prefix` |
//! | A worker's panic reaches the caller once every worker has stopped. | concurrency or cancellation | — | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::a_workers_panic_reaches_the_caller` |
//! | A cancelled costed batch records no cost. | concurrency or cancellation | — | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::a_cancelled_costed_batch_records_nothing` |
//! | A longest-first batch logs its phases, and no other schedule has any. | port contract or isolated crate boundary | REQ-3912 | `tests/crates/vlie-analysis-tests/tests/it/driver_batch_rules.rs::a_longest_first_batch_logs_its_phases` |
//! | A propagated unwind is a cancellation only with a cause. | concurrency or cancellation | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_rules.rs::a_propagated_unwind_is_a_cancellation_only_with_a_cause` |
//! | A panic after the call was stopped is a cancellation. | concurrency or cancellation | — | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_rules.rs::a_panic_after_the_call_was_stopped_is_a_cancellation` |
//! | A failed preparation marks a report once. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-analysis-tests/tests/it/driver_unit_rules.rs::a_failed_preparation_marks_a_report_once` |
//! | A batch takes only the permits that are free and gives them back. | concurrency or cancellation | REQ-7385 | `tests/crates/vlie-analysis-tests/tests/it/driver_shared_pool.rs::a_batch_pass_takes_only_the_permits_that_are_free` |
//! | A failed worker ends a shared pass with its panic or its error. | concurrency or cancellation | — | `tests/crates/vlie-analysis-tests/tests/it/driver_shared_pool.rs::a_failed_worker_ends_a_shared_pass` |
//! | Generated sequences of missing, malformed, empty, removed and recreated files answer as a fresh database. | property over generated input | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/incremental_property/generated.rs::generated_sequences_answer_as_a_fresh_database` |
//! | The module graph and the compilation findings follow a descriptor. | incremental recomputation | REQ-9420 | `tests/crates/vlie-analysis-tests/tests/incremental_property/generated.rs::the_graph_and_the_compilation_follow_a_descriptor` |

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
    diagnostics_for_costed, diagnostics_for_streaming_at, diagnostics_resuming, forcing_totals,
    order_by_cost, resolve_jobs, warm_shared_queries,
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
