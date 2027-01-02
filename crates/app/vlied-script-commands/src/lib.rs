// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace-backed script execution, staged overlay drafts, semantic admission and transaction reporting.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Repeated staged reads and final delta reuse one trial. | incremental recomputation | REQ-6221 | `tests/crates/vlied-tests/tests/it/script.rs::staged_reads_and_final_delta_share_one_draft` |
//! | Empty or unchanged staging needs no draft. | incremental recomputation | REQ-6221 | `tests/crates/vlied-tests/tests/it/script.rs::empty_or_unchanged_staging_never_allocates_a_draft` |
//! | Explicit overlays reuse the existing trial when they describe the same texts, or a cached layered trial when they describe a different state. | incremental recomputation | REQ-0668 | `tests/crates/vlied-tests/tests/it/script.rs::staged_explicit_overlays_reuse_equal_source_states` |
//! | A staged analysis preserves explicit language settings. | incremental recomputation | REQ-3313 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::staged_analysis_keeps_explicit_language_settings` |
//! | Proposed overlay paths enforce workspace confinement, symlink safety, byte limits, and last-write-wins precedence. | configuration, project-model or command-line parsing | REQ-0668 | `tests/crates/vlied-tests/tests/it/overlay_validation_contract.rs::overlay_limits_and_paths` |
//! | Staged snapshots apply creates, edits, deletes, chained renames, and create-then-delete sequences without mutating disk. | a pure data structure or algorithm | REQ-0665, REQ-0668, REQ-6221 | `tests/crates/vlied-tests/tests/it/staged_overlay_contract.rs::staged_snapshot_applies_edits_creates_uncoalesced_create_edit_deletes_and_renames` |
//! | Editor-attached script commits refuse resource ops on open buffers, handle dry-run, and roll back multi-owner conflicts distinctly. | concurrency or cancellation | REQ-6221 | `tests/crates/vlied-tests/tests/it/script_transaction_contract.rs::editor_transaction_handles_resource_refusal_multi_owner_rollback_and_dry_run` |
//! | Editor commit revision membership indexes by connection and canonical path without linear buffer scans. | concurrency or cancellation | REQ-6221 | `tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract.rs::editor_transaction_revision_membership_is_indexed_by_connection_and_path` |
//!
//! ## Review exclusions
//!
//! - Starlark VM tick and heap budget mechanics are tested at their owner
//!   in `vlie-script-tests`; live daemon MCP process transport is tracked
//!   in the v0.0.7 design follow-up issue.

pub mod overlay;
pub mod script;
pub use overlay::read_overlays;

use vlie_salsa::CallCancellation;
use vlied_check::{
    BaselineLoad, CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, LoadTimings,
    Loaded, LoadedCheckContext, Measure, Reporter, check_snapshot,
    compilation_reports_with_class_files, diagnostics, in_working_set,
    installed_diagnostics_config, is_interruption, load, load_ref_overlay_until, load_until,
    load_with_baseline, read_source, render_merged_files, run_loaded_check, working_set_for_check,
    working_set_of,
};
use vlied_edit_commands::{editor_session, transaction};
use vlied_output::{FileDiagnostic, RelatedLocation, output, relativize};
use vlied_watch::watch;
