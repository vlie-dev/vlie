// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a child under a peak-resident-set reporter.
//!
//! The corpus and benchmark drivers measure each child's peak RSS with the
//! external `time` command. `getrusage(RUSAGE_CHILDREN)` gives the highest
//! RSS of every child the process has reaped. One large project would mask
//! the readings of every smaller project run after it.
//!
//! That reporter is not portable, and the measurement it provides is a column
//! in a report rather than a result. BSD `time` (macOS) spells the request
//! `-l`, GNU `time` (Linux) spells it `-v`, each rejects the other's flag, and
//! a machine may have no external `time` installed at all. Asking the wrong way
//! does not degrade the measurement: the reporter exits on the usage error
//! before it ever runs the child, so the *check* fails and reports the child's
//! path as the thing that could not be run. Keeping the choice here, behind a
//! probe with a direct-spawn fallback, is what makes a missing or unfamiliar
//! reporter cost the memory column and nothing else.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};

/// Builds a [`Command`] running `binary` under a peak-RSS reporter if one is
/// available, and running `binary` directly if not.
///
/// Resolves `binary` as a file path relative to the caller and rejects missing
/// or non-file paths before a reporter can turn a spawn error into an exit code.
///
/// The returned command carries only the reporter's own arguments, so a caller
/// appends the child's arguments exactly as it would have without one. The
/// reporter writes its report to the child's stderr, where each caller's
/// `parse_peak_rss` reads it; with no reporter that line is simply absent and
/// the parser reports no memory.
///
/// # Errors
///
/// Fails when `binary` cannot be resolved to a regular file.
pub fn command_reporting_peak_rss(binary: &Path) -> Result<Command> {
    let binary = std::path::absolute(binary)?;
    let metadata = binary
        .metadata()
        .with_context(|| format!("locating executable {}", binary.display()))?;
    ensure!(
        metadata.is_file(),
        "executable {} isn't a file",
        binary.display()
    );

    let mut command = match reporter() {
        Some((program, flag)) => {
            let mut command = Command::new(program);
            command.arg(flag).arg(&binary);
            command
        }
        None => Command::new(binary),
    };
    // A daemon's work would count as neither this command's memory nor its
    // child's.
    command.env("VLIE_NO_DAEMON", "1");
    Ok(command)
}

/// The external `time` and flag this machine accepts for a peak-RSS report, or
/// `None` when it has no usable reporter.
///
/// Probed once per process against a trivial child rather than selected by
/// `cfg!`: the two spellings belong to two different programs that may be
/// installed under the same name, and a compile-time guess fails in exactly the
/// way this module exists to prevent. Both programs print a line containing
/// "maximum resident set size" — BSD in bytes, GNU in kbytes — which is the
/// shape each caller's parser already accepts.
fn reporter() -> Option<(&'static str, &'static str)> {
    static REPORTER: OnceLock<Option<(&str, &str)>> = OnceLock::new();
    *REPORTER.get_or_init(|| {
        ["/usr/bin/time", "time"].into_iter().find_map(|program| {
            let flag = ["-l", "-v"].into_iter().find(|flag| {
                Command::new(program)
                    .arg(flag)
                    .arg("true")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
            })?;
            Some((program, flag))
        })
    })
}
