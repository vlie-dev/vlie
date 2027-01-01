// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cargo xtask command dispatcher for development automation without linking analysis
//! crates.

use std::process::{ExitCode, ExitStatus};

pub mod ci;
pub mod nightly;

/// The status a child ended with, as this process's own.
pub fn exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None::<i32>;
    // A shell reports a child that a signal ended as 128 and the signal.
    let code = status.code().or(signal.map(|signal| 128 + signal));
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

