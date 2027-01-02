// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic publication of a finished temporary file.

use std::io;
use std::path::Path;

/// Filesystem operations at the publication boundary of an atomic edit.
/// The caller owns locking, snapshots, backups and conflict decisions; the
/// adapter supplies the fresh metadata and performs the final filesystem
/// mutation.
pub trait AtomicFileOps {
    /// Reads the current metadata without following symlinks.
    ///
    /// # Errors
    /// Returns the filesystem metadata error.
    fn current_metadata(&self, path: &Path) -> io::Result<std::fs::Metadata>;

    /// Publishes a finished temporary file, replacing the target.
    ///
    /// # Errors
    /// Returns the publication error and releases the temporary file.
    fn publish(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()>;

    /// Publishes a finished temporary file without replacing an existing target.
    ///
    /// # Errors
    /// Returns the publication error and releases the temporary file.
    fn publish_new(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()>;

    /// Removes the target file.
    ///
    /// # Errors
    /// Returns the filesystem removal error.
    fn remove(&self, path: &Path) -> io::Result<()>;
}

/// The native filesystem adapter for atomic file publication.
pub struct NativeFileOps;

impl AtomicFileOps for NativeFileOps {
    fn current_metadata(&self, path: &Path) -> io::Result<std::fs::Metadata> {
        std::fs::symlink_metadata(path)
    }

    fn publish(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
        publish(temporary, path)
    }

    fn publish_new(&self, temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
        temporary
            .persist_noclobber(path)
            .map(|_| ())
            .map_err(|error| error.error)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// Move the finished `temporary` file to `path`, replacing the file there even
/// while a reader or the lock of this process holds it open.
///
/// Windows refuses such a replacement to `MoveFileEx`, which
/// [`tempfile::NamedTempFile::persist`] calls. [`std::fs::rename`] then asks
/// for the POSIX semantics that allow it.
///
/// # Errors
/// Returns the error of the rename, after removing the temporary file.
fn publish(temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let (file, temporary) = temporary.keep().map_err(|error| error.error)?;
    drop(file);
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}
