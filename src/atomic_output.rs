// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic publication of a finished temporary file.

use std::io;
use std::path::Path;

/// Move the finished `temporary` file to `path`, replacing the file there even
/// while a reader or the lock of this process holds it open.
///
/// Windows refuses such a replacement to `MoveFileEx`, which
/// [`tempfile::NamedTempFile::persist`] calls. [`std::fs::rename`] then asks
/// for the POSIX semantics that allow it.
///
/// # Errors
/// Returns the error of the rename, after removing the temporary file.
pub(crate) fn publish(temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let (file, temporary) = temporary.keep().map_err(|error| error.error)?;
    drop(file);
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}
