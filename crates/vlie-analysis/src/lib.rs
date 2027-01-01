// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level diagnostic aggregation for the Vlie platform.
//!
//! [`all_diagnostics`] combines the independently memoized diagnostic stages
//! for one file. [`compute_file_diagnostics`] limits composition to the stages
//! available during startup and under per-file parse caps.
//! It unifies the two emission backends described in the diagnostic reference:
//!
//! - **model by-products** — `lexer` / `parser` / `syntax-analysis`
//!   ([`vlie_parser`]), name resolution ([`vlie_resolve::resolution_diagnostics`]),
//!   and type inference ([`vlie_infer::type_diagnostics`]);
//! - **analyses** — the flow analysis
//!   ([`vlie_cfg::file_flow_diagnostics`]), the semantic analysis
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
//! | Schema identity survives file renumbering and preserves the call and column order. | pure data structure or algorithm | REQ-8538 | `incremental_property::render::schema_identity_uses_file_path_call_and_ordered_columns` |
//! | A relocated JVM accessor or backing field resolves to the same property slot. | bytecode decoding | — | `symbol::tests::property_of_resolves_relocated_property_accessors_and_field` |
//! | A named argument takes one indexed lookup per label. | property over generated input | REQ-9929 | `argument_labels::tests::named_arguments_probe_each_label_once` |
//! | A completed type shared across expressions is traversed once per file. | pure data structure or algorithm | — | `class_files::tests::completed_classes_expand_shared_expression_types_once_per_file` |
//! | Live findings supersede captured answers in the same module and processor scope. | configuration, project-model or command-line parsing | REQ-6938 | `compilation::tests::captured_answers_respect_module_and_processor_scope` |
//! | An earlier source-path miss removes only matching classes. | configuration, project-model or command-line parsing | REQ-5624 | `composition::javac::earlier_source_path_misses_remove_only_the_shared_classes` |
//! | A quoted KDoc link follows edits of its imported target. | incremental recomputation | REQ-9843 | `documentation::tests::quoted_kdoc_tracks_import_and_declaration_edits` |
//! | Malformed links leave adjacent targets intact. | property over generated input | REQ-9843 | `documentation::tests::malformed_kdoc_links_leave_the_next_target_intact` |
//! | Marker levels are shared across bodies and invalidated by edits. | incremental recomputation | REQ-6301 | `hir::kotlin::optin::tests::marker_level_is_shared_across_calls_and_follows_edits` |
//! | Sibling lambda checks share the body's enclosing receivers. | property over generated input | REQ-5904 | `hir::kotlin::outer_receivers::tests::unknown_call_sibling_lambdas_suppress_outer_receiver_linearly` |
//! | Receiver lookup uses the scopes supplied with the body. | pure data structure or algorithm | — | `hir::tests::implicit_receivers_follow_the_supplied_body_scopes` |
//! | Escaped package names follow changes to Kotlin and Java visibility. | incremental recomputation | REQ-1330 | `navigation::qualified::tests::quoted_package_tracks_callable_and_type_edits_in_both_languages` |
//! | Class-name operands preserve identifier and owner boundaries. | configuration, project-model or command-line parsing | REQ-6945 | `processing::tests::operands_keep_binary_and_canonical_owner_prefixes` |
//! | Once all answers are known, later processors are never read. | pure data structure or algorithm | REQ-6943 | `processing::tests::a_decided_round_never_loads_another_processor` |
//! | Processor patterns and unmatched options retain first occurrence order. | pure data structure or algorithm | REQ-6943 | `processing::tests::supported_strings_and_unmatched_options_keep_first_occurrence_order` |
//! | Anonymous sites share a single index and the correct creating expression. | property over generated input | — | `semantic::java::inheritance::anonymous_creations_are_indexed_once_per_context` |
//! | Bound cycles exclude tails and visit each parameter once. | pure data structure or algorithm | REQ-6009 | `semantic::kotlin::generics::bounds::tests::kotlin_bound_walk_visits_each_parameter_once` |
//! | Generated data members follow their own override edges. | pure data structure or algorithm | REQ-6283 | `semantic::kotlin::inheritance::class_kind::tests::generated_members_scan_inherited_methods_once` |
//! | Super call default lookup groups each overload once. | pure data structure or algorithm | REQ-6212 | `semantic::kotlin::inheritance::super_calls::tests::super_defaults_bucket_each_candidate_once` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/it/java_nullability.rs::explicit_unknown_nullability_overrides_source_parameter_defaults` |
//! | Explicit unknown Java nullability leaves a parameter flexible when its declaration comes from source or bytecode. | bytecode decoding | REQ-6152, REQ-3101 | `tests/diagnostics/kotlin/12-nullability/` |
//! | Preview gates and lint follow the compiling JDK, including an older target. | configuration, project-model or command-line parsing | REQ-6224 | `composition::tests::primitive_preview_gates_follow_compiling_jdk` |
//! | A suppression follows an edit of the constant that names it in another file. | incremental recomputation | REQ-1039 | `suppression::tests::a_constant_edited_in_another_file_changes_what_an_annotation_names` |
//! | A Kotlin `super` ambiguity follows an override edited into another file. | incremental recomputation | REQ-5903 | `semantic::kotlin::receivers::tests::super_call_ambiguity_follows_an_override_edited_into_another_file` |
//! | A check of implicit receivers reads the inference result its pass holds and infers no body again. | incremental recomputation | — | `hir::tests::a_check_of_implicit_receivers_infers_no_body_again` |
//! | A diagnostic-stage query revalidates the shared reference index of another file after editing it. | incremental recomputation | REQ-9204 | `semantic::reference_index_tests::diagnostic_stage_reads_and_revalidates_another_files_index` |
//! | Shared driver workers keep the Java and Kotlin gold diagnostics and report order. | concurrency or cancellation | REQ-9893 | `driver::pool::tests::shared_workers_preserve_gold_diagnostics` |
//! | Platform advisories follow archive and workspace membership changes. | incremental recomputation | REQ-7514 | `configuration::tests::platform_faults_follow_archives_and_workspace_membership` |
//! | A root advisory is shown on the module whose descriptor the root holds, also after a Windows verbatim prefix. | a pure data structure or algorithm | REQ-7514 | `configuration::tests::a_root_advisory_names_the_module_of_its_descriptor` |
//! | Root advisory counts follow changes to classpath completeness. | incremental recomputation | REQ-7514 | `configuration::tests::root_counts_follow_membership_and_completeness` |
//! | A saturated parse limits composition to syntax diagnostics. | property over generated input | REQ-8742 | `composition::tests::saturated_parse_caps_diagnostics` |
//! | A slow parse caps composition across memo hits and rebuilds until the text changes. | incremental recomputation | REQ-8742 | `composition::tests::slow_parse_caps_only_untracked_composition` |
//! | A slow parse during planning prevents body forcing and caps collection. | pure data structure or algorithm | REQ-8742 | `composition::tests::slow_parse_in_planning_stays_capped_in_collection` |
//! | A capped first file cannot suppress a later source-path miss. | property over generated input | REQ-5624 | `composition::tests::a_capped_first_file_does_not_hide_a_source_path_miss` |
//! | Successful diagnostic stages survive a stage panic. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::diagnostic_stage_panic_keeps_other_stages` |
//! | A request cancelled before a costed batch starts ends it as cancelled. | concurrency or cancellation | REQ-0788 | `driver::tests::a_costed_batch_cancelled_before_its_first_unit_ends_as_cancelled` |
//! | The first surface that names a job count decides it. | configuration, project-model or command-line parsing | REQ-3205 | `driver::schedule::tests::the_first_surface_that_names_a_job_count_decides_it` |
//! | Cancelling the caller's handle stops every worker of a batch. | concurrency or cancellation | REQ-0788 | `driver::tests::cancelling_the_callers_handle_stops_every_worker` |
//! | Cancellation in a diagnostic stage aborts the unit. | concurrency or cancellation | REQ-1228 | `driver::unit::tests::diagnostic_stage_cancellation_abandons_the_unit` |
//! | A preparatory panic permits diagnostic collection and marks the report partial. | an error path that no source file can reach | REQ-1228 | `driver::longest_first::tests::a_one_time_panic_is_reported_even_when_a_retry_would_succeed` |
//! | Collected findings survive a panic in diagnostic post-processing. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::diagnostic_post_processing_panic_keeps_collected_findings` |
//! | Every failed stage remains visible alongside a source error at the same position. | an error path that no source file can reach | REQ-1228 | `driver::unit::tests::multiple_stage_errors_survive_suppression_and_a_shared_source_error_position` |
//! | Both analysis pool schedules carry the caller's tracing context to worker events. | concurrency or cancellation | REQ-8875 | `tests/it/jobs_invariance.rs::analysis_workers_inherit_the_callers_tracing_context` |
//! | Oversized and 2^30-shared Kotlin typealias expansions recover with zero spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `semantic::kotlin::resolution::tests::oversized_and_exponential_typealiases_emit_no_spurious_diagnostics` |
//! | Deeply nested use-site Kotlin typealias applications stay bounded in inference and emit no spurious diagnostics. | pure data structure or algorithm | REQ-6953 | `semantic::kotlin::resolution::tests::nested_use_site_typealias_application_is_bounded` |
//! | Shared scheduler workers enter the coordinator's tracing span. | concurrency or cancellation | REQ-8875 | `driver::pool::tests::shared_pass_uses_exactly_the_session_jobs` |
//! | Class output directory containment normalizes dot/parent segments and roots and enforces path boundaries. | pure data structure or algorithm | REQ-6836 | `module_graph::placement_tests::path_under_dir_normalizes_dot_parent_and_root_paths` |
//! | A compilation's class output directory exempts only files in that compilation from J25047. | pure data structure or algorithm | REQ-6836 | `module_graph::placement_tests::file_not_on_source_path_isolates_class_output_dir_across_compilations` |
//! | Mutating a compilation's class output directory recomputes J25047. | incremental recomputation | REQ-6836 | `module_graph::placement_tests::file_not_on_source_path_recomputes_when_class_output_dir_changes` |
//! | Each Kotlin semantic diagnostic code has a single registry owner. | pure data structure or algorithm | REQ-7752 | `semantic::kotlin::tests::kotlin_semantic_codes_have_unique_owners` |
//! | Companion receiver resolution emits exactly one specific diagnostic and respects shadowing. | pure data structure or algorithm | REQ-6015 | `semantic::kotlin::tests::companion_receiver_diagnostics_share_classifier_resolution` |
//! | Constructor graph traversal marks all chains reaching a cycle and handles long chains. | property over generated input | REQ-6752 | `semantic::kotlin::construction::tests::constructor_delegation_long_chains_and_cycles` |
//! | Indexed package collision results equal the pairwise visibility and modifier rules. | property over generated input | REQ-5801, REQ-5802 | `semantic::kotlin::redeclaration::package::tests::package_collision_counts_match_pairwise_visibility_and_modifiers` |
//! | Package collision slices have deterministic order. | pure data structure or algorithm | REQ-5802 | `semantic::kotlin::redeclaration::package::tests::package_collision_order_is_independent_of_bucket_iteration` |
//! | Package-level Kotlin top-level redeclarations recompute on top-level edits and backdate on body edits. | incremental recomputation | REQ-5802 | `semantic::kotlin::redeclaration::package::tests::package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit` |
//! | Nested Kotlin class primary constructor parameters shadow outer instance members in property delegate expressions and recompute on parameter edits. | incremental recomputation | REQ-5904 | `hir::kotlin::outer_receivers::tests::nested_constructor_param_in_delegate_recomputes_on_param_edit` |
//! | A compiler `-opt-in` option accepts exactly the markers it names. | configuration, project-model or command-line parsing | REQ-6301 | `hir::kotlin::optin::tests::a_compiler_opt_in_option_accepts_only_the_markers_it_names` |
//! | A library class's member signatures, bounds, delegates and low priority are read from its metadata as from its source. | bytecode decoding | REQ-9433 | `tests/it/member_signatures.rs::a_library_member_is_matched_by_its_metadata_signature` |
//! | Descriptor edits reexecute only module checks whose graph projection changes. | incremental recomputation | REQ-9422 | `module_graph::incremental_tests::a_descriptor_edit_recomputes_only_the_files_that_read_it` |
//! | Exported API type qualifiers tolerate deeply nested syntax. | property over generated input | REQ-9889 | `module_graph::exports_leaks::type_syntax::tests::deep_class_type_qualifiers_use_a_worklist` |
//! | Exported API nested type arguments preserve diagnostic order on a small stack. | property over generated input | REQ-9889 | `module_graph::exports_leaks::type_syntax::tests::deep_nested_type_arguments_preserve_emission_order` |
//! | Compilation findings preserve the maximum multiplicity across groups and discovery order. | pure data structure or algorithm | REQ-9420 | `compilation::tests::merge_findings_preserves_multiset_maximum_and_discovery_order` |
//! | Rendered declarations preserve identity across databases. | pure data structure or algorithm | REQ-9420 | `incremental_property::render::rendered_declarations_preserve_identity_across_databases` |
//! | Incremental observations include parameterized supertype arguments. | incremental recomputation | REQ-9420 | `incremental_property::single_file::rendered_parameterized_supertypes_preserve_arguments` |
//! | Type variable bound walks inspect each edge once even on a long path to a cycle. | a pure data structure or algorithm | REQ-4750 | `semantic::java::redeclaration::tests::bound_cycle_walk_visits_each_edge_once` |
//! | A serializable superclass cycle visits each owner at most once. | a pure data structure or algorithm | REQ-5690 | `semantic::java::serial::tests::serial_superclass_cycles_stop_before_revisiting_an_owner` |
//! | A chain of additions reads each operand once in the search for strings that are too long. | a pure data structure or algorithm | REQ-6806, REQ-6807 | `hir::java::string_limits::tests::a_chain_of_additions_reads_each_operand_once` |
//! | A constant string whose length saturates overflows the recipe of its concatenation. | a pure data structure or algorithm | REQ-6807 | `hir::java::string_limits::tests::a_string_of_saturated_length_overflows_its_recipe` |

#[cfg(test)]
use vlie_test_support as _;

pub mod argument_labels;
pub mod body_classes;
pub mod callables;
pub mod class_files;
mod compilation;
mod composition;
mod configuration;
pub mod counters;
pub mod documentation;
pub mod driver;
pub mod external;
pub mod hir;
#[cfg(test)]
mod incremental_property;
pub mod kotlin_stdlib;
pub mod module_graph;
pub mod navigation;
mod processing;
pub mod reference_types;
pub mod references;
pub mod semantic;
pub mod spelling;
pub mod suppression;
pub mod symbol;
pub mod views;

pub use class_files::{CompletedClassFiles, class_file_diagnostics, class_files_completed};
pub use compilation::{
    CompilationDiagnostic, add_finding, compilation_diagnostics, options_module, werror_diagnostic,
};
pub use composition::{
    all_diagnostics, compute_file_diagnostics, has_source_path_miss, unresolved_name_diagnostics,
};
pub use configuration::configuration_diagnostics;
pub use driver::{
    BatchResult, CostKey, CostLedger, DriverError, DriverEvent, ForcingTotals, Jobs, JobsSource,
    PHASE_TARGET, Resumed, Schedule, StoreCosts, UnitReport, diagnostics_for,
    diagnostics_for_costed, diagnostics_for_streaming, diagnostics_for_streaming_at,
    diagnostics_resuming, forcing_totals, order_by_cost, resolve_jobs, warm_shared_queries,
};
pub use hir::{
    HirCheck, HirContext, HirFileCheck, HirVisitor, builtin_hir_checks, builtin_hir_file_checks,
    hir_diagnostics,
};
pub use module_graph::{ModuleGraph, module_diagnostics};
pub use semantic::{SemanticCheck, SemanticContext, builtin_semantic_checks, semantic_diagnostics};

pub use vlie_common::DiagnosticReport;

use vlie_salsa::{Db, SourceFile};

/// Whether the file belongs to a test compilation in the project model.
/// Files without a known compilation count as production sources.
pub fn is_test_source(db: &dyn Db, file: SourceFile) -> bool {
    vlie_salsa::is_test_source(db, file.file_id(db))
}

/// Size every crate's memo capacities for `budget`.
///
/// One call site for the whole pipeline, so a consumer does not have to know
/// which crates hold LRU-capped queries. See [`vlie_common::MemoBudget`] for
/// what the numbers mean and why the pool term is sized the way it is.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    if let Some(cap) = budget.capacity(128, 8) {
        suppression::set_memo_capacity(db, cap);
        references::set_memo_capacity(db, cap);
        documentation::java::set_memo_capacity(db, cap);
        argument_labels::set_memo_capacity(db, cap);
        class_files::set_memo_capacity(db, cap);
        module_graph::set_memo_capacity(db, cap);
        semantic::set_memo_capacity(db, cap);
        hir::set_memo_capacity(db, cap);
    }
    vlie_parser::queries::set_memo_capacity(db, budget);
    vlie_stubs::set_memo_capacity(db, budget);
    vlie_def::queries::set_memo_capacity(db, budget);
    vlie_resolve::set_memo_capacity(db, budget);
    vlie_hir::set_memo_capacity(db, budget);
    vlie_infer::set_memo_capacity(db, budget);
    vlie_cfg::set_memo_capacity(db, budget);
}
