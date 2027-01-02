// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The pinned Rust formatter process adapter.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use anyhow::{Context, Result};

/// Format generated Rust source through `rustfmt` so the checked-in output is
/// fmt-clean and the change-detection above stays meaningful (an unformatted
/// template would otherwise always differ from the fmt-clean file on disk).
///
/// # Errors
/// Reports a failed formatter, broken input pipe or non-UTF-8 output.
pub fn reformat(workspace_root: &Path, source: &str) -> Result<String> {
    reformat_with(workspace_root, source, formatter_process)
}

/// The result of starting the formatter and sending its input.
pub struct FormatterOutput {
    /// Whether all source bytes were sent to the formatter.
    pub written: std::io::Result<()>,
    /// The completed formatter output.
    pub process: Output,
}

/// Formats a source using a process boundary. Formatter failures take
/// precedence over broken input pipes and retain the formatter's message.
///
/// # Errors
/// Refuses an unstartable or failed formatter, a broken input pipe or invalid
/// UTF-8 output.
pub fn reformat_with(
    workspace_root: &Path,
    source: &str,
    execute: impl FnOnce(Command, &str) -> Result<FormatterOutput>,
) -> Result<String> {
    let mut command = Command::new("rustfmt");
    command
        .args(["--edition", "2024", "--emit", "stdout"])
        // Its toolchain and its configuration are those of this directory.
        .current_dir(workspace_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let FormatterOutput {
        written,
        process: out,
    } = execute(command, source)?;
    if !out.status.success() {
        anyhow::bail!(
            "rustfmt failed to format generated source: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    written.context("writing generated source to rustfmt stdin")?;
    String::from_utf8(out.stdout).context("rustfmt produced non-UTF-8 output")
}

fn formatter_process(mut command: Command, source: &str) -> Result<FormatterOutput> {
    let mut child = command
        .spawn()
        .context("spawning rustfmt to format generated source")?;
    let written = child
        .stdin
        .take()
        .context("rustfmt stdin is not piped")?
        .write_all(source.as_bytes());
    let process = child
        .wait_with_output()
        .context("waiting for rustfmt to finish")?;
    Ok(FormatterOutput { written, process })
}
