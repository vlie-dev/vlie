// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Writing a program that a test then runs. The unit tests of the `xtask`
//! binary include this file too.

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};

/// Write `content` to the file at `path` and make it executable.
///
/// A child process writes the file. `cargo test` runs tests on threads of one
/// process, and a process that one of them starts holds a copy of every open
/// file until it runs its own program. If this process had the file open for
/// writing, such a copy could make running it fail with `Text file busy`.
pub(crate) fn write_executable(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut input = writer.stdin.take().context("the writer has no stdin")?;
    input.write_all(content.as_ref())?;
    drop(input);
    let status = writer.wait()?;
    ensure!(status.success(), "writing {}: {status}", path.display());
    Ok(())
}
