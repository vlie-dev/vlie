// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Loading, checking and reporting workspace diagnostics, incremental analysis, and source scope selection.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A between-wave rebuild supplies the current input texts to reports. | incremental recomputation | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs::run_check_reports_with_rebuilt_inputs` |
//! | Check metrics, fix computation and working-set filtering handle boundaries and malformed models cleanly. | a pure data structure or algorithm | REQ-9907 | `tests/crates/vlied-tests/tests/it/check_core_contract.rs::working_set_and_metrics_cover_boundaries_and_fallback_models` |
//! | Incremental session caches deduplicate duplicate FileIds and refresh on availability or text edits. | incremental recomputation | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_core_contract.rs::session_cache_deduplicates_files_and_handles_availability_and_edits` |
//! | Structural strict validation respects cancellation interrupts and covers Kotlin initializers. | concurrency or cancellation | REQ-8408 | `tests/crates/vlied-tests/tests/it/check_core_contract.rs::strict_validation_respects_interrupt_and_covers_kotlin_and_missing_files` |
//! | CST dumping accepts BOM-only inputs and rejects extensionless or unsupported files. | configuration, project-model or command-line parsing | REQ-3220 | `tests/crates/vlied-tests/tests/it/check_core_contract.rs::cst_dump_accepts_bom_only_and_rejects_unsupported_and_extensionless_paths` |
//! | Workspace loading honors store directories, baseline overrides, ref overlays and cancellation boundaries. | concurrency or cancellation | REQ-0766 | `tests/crates/vlied-tests/tests/it/load_scope_contract.rs::load_ref_overlay_and_cancellable_load_propagate_errors_and_panics` |
//! | Path-scope selection work depends on path depth rather than target count and honors exact files outside working set. | a pure data structure or algorithm | REQ-9907 | `tests/crates/vlied-tests/tests/it/scope_lookup_contract.rs::path_scope_work_depends_on_path_depth_not_target_count` |
//! | Wave promotion, ceiling overflow safety, store cost bounds and worker IPC errors follow their contracts. | an error path that no source file can reach | REQ-9897 | `tests/crates/vlied-tests/tests/it/waves_worker_contract.rs::waves_promotion_ceiling_and_store_costs_handle_all_boundaries` |
//!
//! ## Review exclusions
//!
//! - Git ref diffing in `scope::check_scope` delegates to the external
//!   `git` executable; its end-to-end repository behavior is tracked in
//!   the v0.0.7 integration-to-port follow-up issue.

pub mod check;
pub mod cst_dump;
pub mod diagnostics;
pub mod load;
pub mod scope;
pub mod session;
pub mod sharing;
pub mod store_costs;
pub mod strict;
pub mod waves;
pub mod worker_client;

pub use check::{
    CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckTimings, FileTiming,
    LoadedCheckContext, Measure, SourceStats, check_snapshot, checks_since,
    ensure_complete_sources, in_working_set, in_working_set_with, run_loaded_check,
    working_set_for_check, working_set_of,
};
pub use diagnostics::{Reporter, compilation_reports_with_class_files, render_merged_files};
pub use load::{
    BaselineLoad, LoadConfigError, LoadOptions, LoadTimings, Loaded, PrefetchPolicy, Sources,
    analyze_beside_prefetch, installed_diagnostics_config, is_interruption, load,
    load_effective_baseline, load_ref_overlay_until, load_until, load_with_baseline,
    load_with_sharing, open_store, open_store_in, record_extension_report, size_memos, sweep_wave,
};
pub use scope::{
    ChangedMode, CheckScope, CheckScopeReport, Surroundings, TextInput, WatchScope, read_source,
};
pub use session::Session;
pub use sharing::SharingContext;
pub use store_costs::StoreCosts;
use vlie_salsa::CallCancellation;
use vlied_output::{FileDiagnostic, relativize};
pub use waves::{
    RebuildCeiling, WaveInput, Waves, collect_with_timings_sweeping, collect_with_waves,
    promotes_non_error_to_error,
};
pub use worker_client::{worker_editor_buffers, worker_text_sources};
