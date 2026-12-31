// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opening a file whose content is read only if it is a regular file. The
//! type is checked on the open handle, so a path that changes after an
//! earlier look can't put a FIFO, a pipe or a device in the reader's way.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

/// What a path turned out to name.
pub(crate) enum Opened {
    Regular(File),
    /// A directory, FIFO, socket or device, which is never read.
    Special,
}

/// Open the file at `path`, following links, without waiting for the other
/// end of a FIFO.
pub(crate) fn open(path: &Path) -> io::Result<Opened> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        use rustix::fs::OFlags;

        let flags = OFlags::NONBLOCK | OFlags::NOCTTY;
        options.custom_flags(flags.bits().cast_signed());
    }
    match options.open(path) {
        // A device or a pipe answers no metadata query, or passes for a
        // file in one.
        #[cfg(windows)]
        Ok(file) if !is_disk(&file) => Ok(Opened::Special),
        Ok(file) if file.metadata()?.is_file() => Ok(Opened::Regular(file)),
        Ok(_) => Ok(Opened::Special),
        // A socket can't be opened at all, nor can a directory everywhere.
        Err(error) => match std::fs::metadata(path) {
            Ok(metadata) if !metadata.is_file() => Ok(Opened::Special),
            _ => Err(error),
        },
    }
}

#[cfg(windows)]
fn is_disk(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};

    // SAFETY: the handle is open for as long as `file` is borrowed.
    let kind = unsafe { GetFileType(file.as_raw_handle()) };
    kind == FILE_TYPE_DISK
}

/// The bytes of the regular file at `path`.
///
/// # Errors
/// Returns the filesystem error, or `InvalidInput` for a special file.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    let Opened::Regular(mut file) = open(path)? else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}
