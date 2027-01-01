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
