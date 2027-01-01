// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace-backed script execution, staged overlay drafts, semantic admission and transaction reporting.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A staged analysis preserves explicit language settings. | incremental recomputation | REQ-3313 | `tests/crates/vlied-tests/tests/it/script_staged_analysis_contract.rs::staged_analysis_keeps_explicit_language_settings` |

pub mod overlay;
pub mod script;
pub use overlay::read_overlays;

use vlie_salsa::CallCancellation;
use vlied_check::{BaselineLoad, CheckError, CheckOutcome, CheckRequest, CheckReporting, CheckScope, Loaded, LoadedCheckContext, LoadTimings, Measure, Reporter, check_snapshot, compilation_reports_with_class_files, diagnostics, in_working_set, installed_diagnostics_config, is_interruption, load, load_ref_overlay_until, load_until, load_with_baseline, read_source, render_merged_files, run_loaded_check, working_set_for_check, working_set_of};
use vlied_edit_commands::{editor_session, transaction};
use vlied_watch::watch;
use vlied_output::{FileDiagnostic, RelatedLocation, output, relativize};
