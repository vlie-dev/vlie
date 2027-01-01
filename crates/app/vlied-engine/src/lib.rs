// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Retained workspace command sessions and coordination of checks, navigation, scripts and edit operations.

pub mod check;
mod check_fix_session;
mod navigation;
mod overlay;
pub mod workspace_session;

pub use check::{run_check, run_check_for_output, run_check_scoped};
pub use workspace_session::{CallCancellation, EditorRun, QueryError, QueryResult, RunSource, WorkspaceSession, run_script_with_editor};

use vlied_check::{BaselineLoad, CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, CheckTimings, LoadConfigError, LoadOptions, Loaded, PrefetchPolicy, Sources, StoreCosts, WaveInput, Waves, RebuildCeiling, analyze_beside_prefetch, check_snapshot, checks_since, collect_with_timings_sweeping, collect_with_waves, ensure_complete_sources, installed_diagnostics_config, is_interruption, load, load_effective_baseline, record_extension_report, scope, strict, size_memos, sweep_wave, working_set_of};
use vlied_edit_commands::transaction;
use vlied_output::relativize;
