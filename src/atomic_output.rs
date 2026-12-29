// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic publication of complete CLI reports.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

/// Replace `path` with `payload` atomically, creating the file if absent.
/// Readers holding an open file continue to see the previous report.
/// On Unix, new reports honor the process umask and replacements retain
/// the access permission bits of the existing regular file.
///
/// # Errors
/// Returns an I/O error when the temporary file cannot be created, written,
/// given its permissions, or renamed into place, or the destination is a
/// special file. A failed publication removes the temporary file.
pub fn write(path: &Path, payload: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    let mut existing_mode = None;
    // Replacement renames the directory entry itself. Reject special file
    // types (such as devices and sockets) that a rename could replace.
    match std::fs::symlink_metadata(path) {
        Ok(metadata)
            if !metadata.is_file() && !metadata.is_dir() && !metadata.file_type().is_symlink() =>
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "report destination is not a regular file",
            ));
        }
        #[cfg(unix)]
        Ok(metadata) if metadata.is_file() => {
            // Limit the temporary file to the existing access permissions
            // even when the current call has a less restrictive umask.
            let mode = metadata.permissions().mode() & 0o777;
            options.mode(mode);
            existing_mode = Some(mode);
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    // Ordinary file creation lets the OS apply the umask for a new report.
    let mut temporary = tempfile::Builder::new().make_in(parent, |path| options.open(path))?;
    temporary.write_all(payload)?;
    #[cfg(unix)]
    if let Some(mode) = existing_mode {
        // A more restrictive umask may have removed some existing access
        // bits at creation. Restore them before publishing the replacement.
        temporary
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    publish(temporary, path)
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
pub(crate) fn publish(temporary: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let (file, temporary) = temporary.keep().map_err(|error| error.error)?;
    drop(file);
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_keeps_the_previous_file_intact() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        write(&path, b"previous report").unwrap();
        let previous = directory.path().join("previous.json");
        std::fs::hard_link(&path, &previous).unwrap();

        write(&path, b"new report").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new report");
        assert_eq!(std::fs::read(&previous).unwrap(), b"previous report");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn replacement_leaves_an_open_reader_its_report() {
        use std::io::Read as _;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        write(&path, b"previous report").unwrap();
        let mut reader = std::fs::File::open(&path).unwrap();

        write(&path, b"new report").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new report");
        let mut previous = Vec::new();
        reader.read_to_end(&mut previous).unwrap();
        assert_eq!(previous, b"previous report");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacement_preserves_existing_access_mode() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        std::fs::write(&path, b"previous report").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();

        write(&path, b"new report").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new report");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn publication_failure_leaves_no_temporary_file() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("report.json");
        std::fs::create_dir(&target).unwrap();
        let sentinel = target.join("sentinel");
        std::fs::write(&sentinel, b"keep").unwrap();

        // The temporary file can be written but cannot replace a directory.
        assert!(write(&target, b"report").is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

        let missing = directory.path().join("missing/report.json");
        assert_eq!(
            write(&missing, b"report").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn publication_does_not_replace_a_socket() {
        use std::os::unix::fs::FileTypeExt as _;
        use std::os::unix::net::UnixListener;

        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("report.sock");
        let _listener = UnixListener::bind(&target).unwrap();
        assert_eq!(
            write(&target, b"report").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(
            std::fs::symlink_metadata(&target)
                .unwrap()
                .file_type()
                .is_socket()
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
