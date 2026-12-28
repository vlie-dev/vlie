// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the `xtask` executable.

mod executable;
mod installers;
mod license_headers;
mod release;
mod release_archives;
mod release_pgo;
mod release_smoke;
mod release_workflow;
mod support;

/// The `xtask` binary. A `cargo nextest` archive replayed on another runner
/// names it at run time, where the compile-time path doesn't exist.
fn xtask() -> std::ffi::OsString {
    std::env::var_os("NEXTEST_BIN_EXE_xtask")
        .or_else(|| std::env::var_os("CARGO_BIN_EXE_xtask"))
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_xtask").into())
}
