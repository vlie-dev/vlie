// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Loading, checking and reporting workspace diagnostics, incremental analysis, and source scope selection.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A between-wave rebuild supplies the current input texts to reports. | incremental recomputation | REQ-9897 | `tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs::run_check_reports_with_rebuilt_inputs` |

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
    load_with_sharing, open_store, record_extension_report, size_memos, sweep_wave,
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
