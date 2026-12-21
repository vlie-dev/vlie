// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a child under a peak-resident-set reporter.
//!
//! `check-corpus` and `bench check` both want one number the child cannot
//! report about itself: its own peak RSS. `getrusage(RUSAGE_CHILDREN)` cannot
//! serve here — it is a high-water mark across every child the process has ever
//! reaped, so after one elasticsearch every later reading would be
//! elasticsearch's. `/usr/bin/time` accounts for each child separately, which
//! is why both call sites spawn through it.
//!
//! That reporter is not portable, and the measurement it provides is a column
//! in a report rather than a result. BSD `time` (macOS) spells the request
//! `-l`, GNU `time` (Linux) spells it `-v`, each rejects the other's flag, and
//! a machine may have no `/usr/bin/time` installed at all. Asking the wrong way
//! does not degrade the measurement: the reporter exits on the usage error
//! before it ever runs the child, so the *check* fails and reports the child's
//! path as the thing that could not be run. Keeping the choice here, behind a
//! probe with a direct-spawn fallback, is what makes a missing or unfamiliar
//! reporter cost the memory column and nothing else.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The reporter both call sites spawn through, when this machine has it.
const REPORTER: &str = "/usr/bin/time";

/// Builds a [`Command`] running `binary` under a peak-RSS reporter if one is
/// available, and running `binary` directly if not.
///
/// The returned command carries only the reporter's own arguments, so a caller
/// appends the child's arguments exactly as it would have without one. The
/// reporter writes its report to the child's stderr, where each caller's
/// `parse_peak_rss` reads it; with no reporter that line is simply absent and
/// the parser reports no memory, which both callers already handle.
pub fn command_reporting_peak_rss(binary: &Path) -> Command {
    match reporter_flag() {
        Some(flag) => {
            let mut command = Command::new(REPORTER);
            command.arg(flag).arg(binary);
            command
        }
        None => Command::new(binary),
    }
}

/// The flag this machine's `/usr/bin/time` accepts for a peak-RSS report, or
/// `None` when it has no usable reporter.
///
/// Probed once per process against a trivial child rather than selected by
/// `cfg!`: the two spellings belong to two different programs that may be
/// installed under the same path, and a compile-time guess fails in exactly the
/// way this module exists to prevent. Both programs print a line containing
/// "maximum resident set size" — BSD in bytes, GNU in kbytes — which is the
/// shape each caller's parser already accepts.
fn reporter_flag() -> Option<&'static str> {
    static FLAG: OnceLock<Option<&'static str>> = OnceLock::new();

    *FLAG.get_or_init(|| {
        if !Path::new(REPORTER).exists() {
            return None;
        }
        ["-l", "-v"].into_iter().find(|flag| {
            Command::new(REPORTER)
                .arg(flag)
                .arg("true")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    })
}
