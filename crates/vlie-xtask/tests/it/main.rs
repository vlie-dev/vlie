// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the `xtask` executable.

use vlie_test_support as _;

mod check_python;
#[cfg(unix)]
mod coverage_commands;
mod editor_workflows;
mod fuzz_workflow;
mod installers;
mod license_headers;
mod linux_packages;
mod network_scripts;
mod nightly_workflow;
mod release;
mod release_archives;
#[cfg(target_os = "linux")]
mod release_first_use;
mod release_pgo;
mod release_prepare;
mod release_smoke;
mod release_workflow;
mod stub_checks;
mod support;
mod test_jobs_workflow;
mod workflow_rules;

/// The `xtask` binary. A `cargo nextest` archive replayed on another runner
/// names it at run time, where the compile-time path doesn't exist.
fn xtask() -> std::ffi::OsString {
    std::env::var_os("NEXTEST_BIN_EXE_xtask")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_xtask"))
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_xtask").into())
}

/// The shared Rust test stub binary used in place of Python stand-ins.
fn test_stub() -> std::ffi::OsString {
    std::env::var_os("NEXTEST_BIN_EXE_xtask-test-stub")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_xtask-test-stub"))
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_xtask-test-stub").into())
}
