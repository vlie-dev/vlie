// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watch-mode diagnostic updates, source change batches, and interruption of the watch loop.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Watch change sources degrade gracefully when one source fails and fail when both sources fail. | an error path that no source file can reach | REQ-8265 | `tests/crates/vlied-tests/tests/it/watch_lifecycle_contract.rs::watch_change_sources_start_watcher_watch_roots_and_emit_output_cover_all_paths` |
//! | A stderr write failure during watch startup stops and joins the background scanner cleanly. | an error path that no source file can reach | REQ-8265 | `tests/crates/vlied-tests/tests/it/watch_lifecycle_contract.rs::change_sources_drops_scanner_on_stderr_stream_failure` |
//! | Process interrupt guard catches SIGINT, enforces single ownership, and restores the prior signal handler on drop. | concurrency or cancellation | REQ-8265 | `tests/crates/vlied-tests/tests/it/watch_lifecycle_contract.rs::interrupt_guard_catches_real_sigint_and_restores_previous_disposition` |
//! | Watch sessions apply disk edits, file deletions, working-set scoping, strict validation, and interruption cleanly across batches. | incremental recomputation | REQ-8265 | `tests/crates/vlied-tests/tests/it/watch_lifecycle_contract.rs::watch_session_covers_project_dir_paths_scope_strict_validation_and_deletions` |
//! | Watch output writes and overwrites `--output` files atomically across batches. | an error path that no source file can reach | REQ-9501 | `tests/crates/vlied-tests/tests/it/watch_output_engine.rs::emit_watch_output_writes_and_overwrites_file` |
//!
//! ## Review exclusions
//!
//! - Native OS signal delivery (`SIGINT`) and OS file-watcher backends are
//!   tested against real OS primitives where no mock port exists; further
//!   port extraction is tracked in the v0.0.7 design follow-up issue.

pub mod watch;
pub use watch::{WatchError, WatchOptions, run_check_watch};

use vlied_check::{
    BaselineLoad, ChangedMode, CheckError, CheckScopeReport, LoadConfigError, Loaded, Reporter,
    WatchScope, compilation_reports_with_class_files, in_working_set_with,
    installed_diagnostics_config, load_with_baseline, render_merged_files, scope, strict,
    worker_text_sources, working_set_of,
};
use vlied_output::{FileDiagnostic, output, stale_model_diagnostic};
