// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained workspace command sessions and coordination of checks, navigation, scripts and edit operations.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Check with fixes uses one draft for trial analysis and none when the workspace needs no fixes; dry-run and refused writes keep its source inputs. | incremental recomputation | REQ-8881, REQ-8882 | `tests/crates/vlied-tests/tests/it/check_fix_engine.rs::retained_session_restores_overlays_on_dry_run_and_write_error` |

pub mod check;
mod check_fix_session;
mod navigation;
mod overlay;
pub mod workspace_session;

pub use check::{run_check, run_check_for_output, run_check_scoped};
pub use workspace_session::{
    CallCancellation, EditorRun, QueryError, QueryResult, RunSource, WorkspaceSession,
    run_script_with_editor,
};

use vlied_check::{
    BaselineLoad, CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, CheckTimings,
    LoadConfigError, LoadOptions, Loaded, PrefetchPolicy, RebuildCeiling, Sources, StoreCosts,
    WaveInput, Waves, analyze_beside_prefetch, check_snapshot, checks_since,
    collect_with_timings_sweeping, collect_with_waves, ensure_complete_sources,
    installed_diagnostics_config, is_interruption, load, load_effective_baseline,
    record_extension_report, scope, size_memos, strict, sweep_wave, working_set_of,
};
use vlied_edit_commands::transaction;
use vlied_output::relativize;
