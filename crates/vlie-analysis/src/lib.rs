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
//! | Preview gates and lint follow the compiling JDK, including an older target. | configuration, project-model or command-line parsing | REQ-6224 | `composition::tests::primitive_preview_gates_follow_compiling_jdk` |
//! | A suppression follows an edit of the constant that names it in another file. | incremental recomputation | REQ-1039 | `suppression::tests::a_constant_edited_in_another_file_changes_what_an_annotation_names` |
//! | A Kotlin `super` ambiguity follows an override edited into another file. | incremental recomputation | REQ-5903 | `semantic::kotlin::receivers::tests::super_call_ambiguity_follows_an_override_edited_into_another_file` |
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
//! | Both analysis pool schedules carry the caller's tracing context to worker events. | concurrency or cancellation | REQ-8875 | `tests/jobs_invariance.rs::analysis_workers_inherit_the_callers_tracing_context` |
//! | Shared scheduler workers enter the coordinator's tracing span. | concurrency or cancellation | REQ-8875 | `driver::pool::tests::shared_pass_uses_exactly_the_session_jobs` |
//! | Class output directory containment normalizes dot/parent segments and roots and enforces path boundaries. | pure data structure or algorithm | REQ-6836 | `module_graph::tests::path_under_dir_normalizes_dot_parent_and_root_paths` |
//! | A compilation's class output directory exempts only files in that compilation from J25047. | pure data structure or algorithm | REQ-6836 | `module_graph::tests::file_not_on_source_path_isolates_class_output_dir_across_compilations` |
//! | Mutating a compilation's class output directory recomputes J25047. | incremental recomputation | REQ-6836 | `module_graph::tests::file_not_on_source_path_recomputes_when_class_output_dir_changes` |
//! | Package-level Kotlin top-level redeclarations recompute on top-level edits and backdate on body edits. | incremental recomputation | REQ-5802 | `semantic::kotlin::redeclaration::package::tests::package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit` |
//! | Nested Kotlin class primary constructor parameters shadow outer instance members in property delegate expressions and recompute on parameter edits. | incremental recomputation | REQ-5904 | `hir::kotlin::outer_receivers::tests::nested_constructor_param_in_delegate_recomputes_on_param_edit` |

pub mod argument_labels;
pub mod body_classes;
pub mod callables;
pub mod class_files;
pub mod compilation;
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
pub use compilation::{CompilationDiagnostic, compilation_diagnostics, werror_diagnostic};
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
