// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watch-mode diagnostic updates, source change batches, and interruption of the watch loop.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A watched change propagates from the watcher to the database. | incremental recomputation | REQ-8259 | `tests/crates/vlied-tests/tests/it/watch_engine.rs::change_propagation_mock_watcher_to_salsa` |

pub mod watch;
pub use watch::{WatchError, WatchOptions, run_check_watch};

use vlied_check::{
    BaselineLoad, ChangedMode, CheckError, CheckScopeReport, LoadConfigError, Loaded, Reporter,
    WatchScope, compilation_reports_with_class_files, in_working_set_with,
    installed_diagnostics_config, load_with_baseline, render_merged_files, scope, strict,
    worker_text_sources, working_set_of,
};
use vlied_output::{FileDiagnostic, output, stale_model_diagnostic};
