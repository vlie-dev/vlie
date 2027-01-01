// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Development automation, public verification planner, workflow and
//! release contract tests, and executable substitutes.

use vlie_test_support as _;

mod check_python;
mod checksums_api;
mod contribution_api;
#[cfg(unix)]
mod coverage_commands;
mod coverage_plan_api;
mod editor_protocol_api;
mod editor_workflows;
mod fuzz_workflow;
mod installers;
mod license_headers;
mod linux_packages;
mod network_scripts;
mod nightly_workflow;
mod policy_api;
mod release;
mod release_archives;
#[cfg(target_os = "linux")]
mod release_first_use;
mod release_pgo;
mod release_prepare;
mod release_smoke;
mod release_workflow;
mod report_api;
mod server_notices;
mod slots_api;
mod stub_checks;
mod support;
mod sweep_api;
mod test_jobs_workflow;
mod verification_scope;
mod workflow_rules;
mod workspace_api;
mod worktree_api;

/// The `xtask` binary. A `cargo nextest` archive replayed on another runner
/// names it at run time, where the compile-time path doesn't exist.
fn xtask() -> std::ffi::OsString {
    vlie_test_support::workspace_bin("vlie-xtask", "xtask").into_os_string()
}

/// The shared Rust test stub binary used in place of Python stand-ins.
fn test_stub() -> std::ffi::OsString {
    vlie_test_support::workspace_bin("vlie-xtask-tests", "xtask-test-stub").into_os_string()
}

mod verification_graph;
mod verification_jobs;

mod test_subjects;
