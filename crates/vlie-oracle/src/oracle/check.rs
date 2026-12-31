// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `vlie check` every oracle mode compares with its compiler, and
//! whether a run of it holds a verdict (REQ-9701).

use std::path::Path;
use std::process::{Command, ExitStatus, Output};

use anyhow::{Context, Result, bail};

use super::parse::{Level, ToolDiagnostic, parse_vlie_line};

/// The `vlie check` every oracle mode compares with its compiler: errors and
/// warnings as JSON. `--limit 0` lists them all, because a diagnostic cut
/// from the list would read as one `vlie` doesn't report. `--no-sync` keeps
/// the model the compiler's runs were planned from, which a sync of a project
/// whose build files changed would replace.
pub(super) fn check_command(vlie: &Path) -> Command {
    let mut command = Command::new(vlie);
    command.args(["check", "--all", "--no-sync", "--format", "json"]);
    command.args(["--min-severity", "warning", "--limit", "0"]);
    command
}

/// The errors and warnings a finished [`check_command`] printed.
///
/// # Errors
///
/// The run holds no verdict when it exits with another status than `0` or
/// `1`, prints a line that is no diagnostic, or exits with `1` and prints no
/// error, because `vlie check` exits with `1` only for an error it prints.
pub(super) fn check_diagnostics(output: &Output) -> Result<Vec<ToolDiagnostic>> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(exit) = abnormal_exit(output.status, &[0, 1]) {
        bail!("vlie check {exit}{}", first_line(&stderr));
    }
    let mut diagnostics = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        diagnostics
            .extend(parse_vlie_line(line).with_context(|| {
                format!("vlie check printed no diagnostic{}", first_line(line))
            })?);
    }
    if output.status.code() == Some(1) && !diagnostics.iter().any(|d| d.level == Level::Error) {
        bail!(
            "vlie check exited with status 1 and printed no error{}",
            first_line(&stderr)
        );
    }
    Ok(diagnostics)
}

/// The first line the tool printed, cut to a length a report line can hold.
pub(super) fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    line.map_or_else(String::new, |l| {
        let cut: String = l.chars().take(200).collect();
        format!(": {cut}")
    })
}

/// Names how a child exited when the exit can't produce a verdict, or `None`
/// when the exit is one of `valid` codes.
pub(super) fn abnormal_exit(status: ExitStatus, valid: &[i32]) -> Option<String> {
    match status.code() {
        Some(code) if valid.contains(&code) => None,
        Some(code) => Some(format!("exited with status {code}")),
        None => Some("ended without an exit status (killed by a signal)".to_string()),
    }
}
