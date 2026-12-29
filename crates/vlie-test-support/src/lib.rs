// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tests of several crates share: writing a program that a test
//! then runs.
//!
//! Tests run on threads of one process, and a process that one of them
//! starts holds a copy of every open file until it runs its own program. On
//! Unix a file that any process holds open for writing can't run (`Text file
//! busy`), so here a child process does the writing and the test process
//! never opens the file.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A written program runs while other threads start processes | concurrency or cancellation | — | `tests/it/main.rs::a_written_program_runs_while_other_threads_start_processes` |
//! | Writing and copying don't depend on the caller's `PATH` | unit | — | `tests/it/main.rs::a_program_is_written_and_copied_with_an_empty_path` |

use std::io;
use std::path::Path;

/// Write `content` to a new file at `path`, replacing any file there, and
/// make it executable. The directory of `path` must exist.
///
/// # Errors
///
/// Fails when the file can't be written.
pub fn write_executable(path: impl AsRef<Path>, content: impl AsRef<[u8]>) -> io::Result<()> {
    imp::write(path.as_ref(), content.as_ref())
}

/// Copy the program at `from` to a new file at `to`, replacing any file
/// there, and make it executable.
///
/// # Errors
///
/// Fails when the file can't be copied.
pub fn copy_executable(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    imp::copy(from.as_ref(), to.as_ref())
}

#[cfg(unix)]
mod imp {
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Stdio};

    /// `path` as a command operand that no program reads as an option.
    fn operand(path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            Path::new(".").join(path)
        }
    }

    // Each script removes the old file first: a thread that wrote it in this
    // process may have left a copy of its descriptor in another child, and
    // that descriptor names the old file, not the new one.
    //
    // A test may narrow its own `PATH`, so `command -p` finds the tools on
    // the system's default one.

    pub(super) fn write(path: &Path, content: &[u8]) -> io::Result<()> {
        let mut writer = Command::new("/bin/sh")
            .args([
                "-c",
                r#"command -p rm -f "$1" && command -p cat > "$1" && command -p chmod 755 "$1""#,
                "sh",
            ])
            .arg(operand(path))
            .stdin(Stdio::piped())
            .spawn()?;
        // The pipe closes at the end of this statement, which ends `cat`.
        let written = writer
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("the writer has no stdin"))
            .and_then(|mut input| input.write_all(content));
        check(writer.wait()?, path)?;
        written
    }

    pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
        let status = Command::new("/bin/sh")
            .args([
                "-c",
                r#"command -p rm -f "$2" && command -p cp "$1" "$2" && command -p chmod 755 "$2""#,
                "sh",
            ])
            .args([operand(from), operand(to)])
            .status()?;
        check(status, to)
    }

    fn check(status: ExitStatus, path: &Path) -> io::Result<()> {
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "writing {}: {status}",
                path.display()
            )))
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::io;
    use std::path::Path;

    pub(super) fn write(path: &Path, content: &[u8]) -> io::Result<()> {
        std::fs::write(path, content)
    }

    pub(super) fn copy(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::copy(from, to).map(drop)
    }
}
