// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opening a file whose content is read only if it is a regular file, through
//! the handles of [`vlie_runtime::filesystem`]. The type and, in a confined
//! worker, the authority are checked on the open handle, so a path that
//! changes after an earlier look can't put a link, a FIFO, a pipe or a device
//! in the reader's way.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use vlie_runtime::filesystem;

/// What a path turned out to name.
pub enum Opened {
    /// A regular file opened for reading.
    Regular(File),
    /// A directory, FIFO, socket or device, which is never read.
    Special,
}

/// Open the build input at `path` without waiting for the other end of a
/// FIFO.
///
/// # Errors
/// Returns the underlying filesystem error when opening fails for a regular file.
pub fn open(path: &Path) -> io::Result<Opened> {
    match filesystem::open_read(path) {
        Ok(file) => Ok(Opened::Regular(file)),
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(Opened::Special),
        // A directory can't be opened as a file everywhere.
        Err(error) => match filesystem::read_metadata(path) {
            Ok(metadata) if !metadata.is_file() => Ok(Opened::Special),
            _ => Err(error),
        },
    }
}

/// The bytes of the build input at `path`.
///
/// # Errors
/// Returns the filesystem error, or `InvalidInput` for a special file.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    filesystem::open_read(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The bytes of the workspace's own file at `path`, such as its
/// configuration, which holds at most `limit`.
///
/// # Errors
/// Returns the filesystem error, `InvalidInput` for a special file, or
/// `InvalidData` for a file over the limit.
pub fn read_workspace(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    filesystem::open_workspace_read(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds the limit of {limit} bytes"),
        ));
    }
    Ok(bytes)
}

/// [`read_workspace`] of a UTF-8 text.
///
/// # Errors
/// Returns what [`read_workspace`] does, or `InvalidData` for other text.
pub fn read_workspace_text(path: &Path, limit: u64) -> io::Result<String> {
    String::from_utf8(read_workspace(path, limit)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
