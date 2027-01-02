// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public runtime scheduler, cancellation, confined filesystem, and telemetry tests.
//!
//! What the tests of `vlie-runtime` share: a test that runs again in a process
//! of its own, a FIFO, and system calls that fail.

#[cfg(test)]
use vlie_test_support as _;

use std::process::Command;

#[cfg(target_os = "linux")]
pub mod faults;

const CHILD: &str = "VLIE_RUNTIME_TEST_CHILD";

/// Whether this process is one that [`run_again`] started.
pub fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Runs the test named `test` of this executable alone in another process, for
/// a property of the process that is read once or that a test can't undo.
/// `set` gives that process its environment or its working directory.
///
/// # Panics
/// If the test fails there or doesn't exist.
pub fn run_again(test: &str, set: impl FnOnce(&mut Command)) {
    let executable = std::env::current_exe().expect("a test has an executable");
    let mut command = Command::new(executable);
    command
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1");
    set(&mut command);
    let output = command.output().expect("the test executable starts");
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && report.contains("1 passed"),
        "{test}: {output:?}"
    );
}

/// Creates a FIFO at `path`.
///
/// # Errors
/// Returns the system's error, as for a path that is taken.
#[cfg(unix)]
pub fn fifo(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;

    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: the path is a live NUL-terminated string.
    if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
