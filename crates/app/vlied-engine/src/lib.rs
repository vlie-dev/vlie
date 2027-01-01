// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core engine workspace sessions, check, fix, refactor, script, watch
//! loop, and LMDB CostLedger adapter.
//!
//! Core Vlie engine operations: workspace sessions, editor sessions, overlays,
//! batch and watch checks, quickfix code actions, formatting, refactoring, navigation,
//! Starlark scripts, and atomic transactions.

#[cfg(test)]
use vlie_test_support as _;

pub mod check;
pub mod check_fix;
pub mod cst_dump;
pub mod diagnostics;
pub mod editor_session;
pub mod fix;
pub mod load;
pub mod navigation;
pub mod overlay;
pub mod refactor;
pub mod scope;
pub mod script;
pub mod session;
pub mod strict;
pub mod transaction;
pub mod watch;
pub mod waves;
pub mod worker_client;
pub mod workspace_session;

pub use check::{
    CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckTimings, FileTiming,
    LoadedCheckContext, Measure, SourceStats, check_snapshot, checks_since,
    ensure_complete_sources, in_working_set, in_working_set_with, run_check, run_check_for_output,
    run_check_scoped, run_loaded_check, working_set_for_check, working_set_of,
};
pub use diagnostics::{Reporter, compilation_reports_with_class_files, render_merged_files};
pub use load::{
    BaselineLoad, LoadConfigError, LoadOptions, LoadTimings, Loaded, PrefetchPolicy, Sources,
    analyze_beside_prefetch, installed_diagnostics_config, is_interruption, load,
    load_effective_baseline, load_ref_overlay_until, load_until, load_with_baseline,
    load_with_sharing, open_store, record_extension_report, size_memos, sweep_wave,
};
pub use overlay::read_overlays;
pub use scope::{
    ChangedMode, CheckScope, CheckScopeReport, Surroundings, TextInput, WatchScope, read_source,
};
pub use session::Session;
pub use vlied_output::{
    FileDiagnostic, RelatedLocation, STDIN_NAME, agent, init, output, relativize,
    stale_model_diagnostic, version,
};
pub use watch::{WatchError, WatchOptions, run_check_watch};
pub use waves::{
    RebuildCeiling, WaveInput, Waves, collect_with_timings_sweeping, collect_with_waves,
    promotes_non_error_to_error,
};
pub use worker_client::{worker_editor_buffers, worker_text_sources};
pub use workspace_session::{
    CallCancellation, EditorRun, QueryError, QueryResult, RunSource, SharingContext,
    WorkspaceSession, run_script_with_editor,
};

pub mod store_costs;
pub use store_costs::StoreCosts;
