// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The engine's writes to its standard streams, each of which may fail.

use std::fmt;
use std::io::{self, Write as _};

/// Writes a line of status, a warning or an error to stderr. A full or broken
/// stderr leaves nothing to report that to, and must not turn the run's exit
/// code into a panic's (`REQ-3227`).
pub(crate) fn report(line: fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr(), "{line}");
}

/// Writes `output`, the command's result, to stdout and flushes it.
///
/// Returns the exit code of a failed run, `2`, once a failed write has been
/// reported.
pub(crate) fn emit(output: fmt::Arguments<'_>) -> Result<(), i32> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_fmt(output)
        .and_then(|()| stdout.flush())
        .map_err(|e| {
            report(format_args!("Error: could not write to stdout: {e}"));
            2
        })
}
