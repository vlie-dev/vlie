// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic publication of a complete file through one opened parent directory.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write as _};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Access, SCOPE, Scope, invalid, platform};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Replace `path` with `payload` atomically, creating the file if absent.
/// Readers holding an open file continue to see the previous contents. On
/// Unix, a new file honors the process umask and a replacement retains the
/// access permission bits of the existing regular file.
///
/// A confined worker opens the parent directory under the workspace grant
/// without following links, and creates, inspects and renames every name
/// relative to that handle.
///
/// # Errors
/// Returns an error when the destination is refused or is a special file,
/// or when the temporary file cannot be created, written, given its
/// permissions or renamed into place. A failed publication removes the
/// temporary file.
pub fn publish_workspace_file(path: &Path, payload: &[u8]) -> io::Result<()> {
    let destination = match SCOPE.get() {
        Some(scope) => Destination::confined(scope, path)?,
        None => Destination::standalone(path)?,
    };
    destination.publish(payload)
}

/// The directory a publication happens in.
enum Parent {
    Handle(File),
    Path(PathBuf),
}

struct Destination {
    parent: Parent,
    name: OsString,
}

impl Destination {
    fn confined(scope: &Scope, path: &Path) -> io::Result<Self> {
        let (parent, name) = scope.parent(path, true)?;
        Ok(Self {
            parent: Parent::Handle(parent),
            name,
        })
    }

    fn standalone(path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| invalid("target has no file name"))?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Ok(Self {
            parent: Parent::Path(parent.to_path_buf()),
            name: name.to_owned(),
        })
    }

    /// What the destination name holds now, if anything.
    fn existing(&self) -> io::Result<Option<Metadata>> {
        let found = match &self.parent {
            Parent::Handle(parent) => platform::open_relative(parent, &self.name, Access::Inspect)
                .and_then(|file| file.metadata()),
            Parent::Path(parent) => fs::symlink_metadata(parent.join(&self.name)),
        };
        match found {
            Ok(metadata) => Ok(Some(metadata)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Create `name` exclusively. On Unix it gets at most `mode`, less the
    /// umask.
    fn create(&self, name: &OsStr, mode: Option<u32>) -> io::Result<File> {
        match &self.parent {
            Parent::Handle(parent) => platform::create_file(parent, name, mode),
            Parent::Path(parent) => {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                if let Some(mode) = mode {
                    options.mode(mode);
                }
                #[cfg(not(unix))]
                let _ = mode;
                options.open(parent.join(name))
            }
        }
    }

    /// Move `temporary` over the destination.
    fn rename(&self, temporary: &OsStr) -> io::Result<()> {
        match &self.parent {
            Parent::Handle(parent) => platform::rename_file(parent, temporary, parent, &self.name),
            // `std::fs::rename` asks Windows for the POSIX semantics that
            // replace a file a reader holds open.
            Parent::Path(parent) => fs::rename(parent.join(temporary), parent.join(&self.name)),
        }
    }

    fn discard(&self, temporary: &OsStr) {
        let _ = match &self.parent {
            Parent::Handle(parent) => platform::remove_entry(parent, temporary, false),
            Parent::Path(parent) => fs::remove_file(parent.join(temporary)),
        };
    }

    fn publish(&self, payload: &[u8]) -> io::Result<()> {
        // Replacement renames the directory entry itself. Reject special file
        // types (such as devices and sockets) that a rename could replace.
        let mode = match self.existing()? {
            Some(metadata)
                if !metadata.is_file()
                    && !metadata.is_dir()
                    && !metadata.file_type().is_symlink() =>
            {
                return Err(invalid("report destination is not a regular file"));
            }
            #[cfg(unix)]
            Some(metadata) if metadata.is_file() => Some(metadata.permissions().mode() & 0o777),
            _ => None,
        };
        let (temporary, file) = loop {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temporary = OsString::from(format!(
                ".vlie-publish.{}.{sequence}.tmp",
                std::process::id()
            ));
            if temporary == self.name {
                continue;
            }
            match self.create(&temporary, mode) {
                Ok(file) => break (temporary, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        let published = fill(file, payload, mode).and_then(|()| self.rename(&temporary));
        if published.is_err() {
            self.discard(&temporary);
        }
        published
    }
}

fn fill(mut file: File, payload: &[u8], mode: Option<u32>) -> io::Result<()> {
    file.write_all(payload)?;
    // A more restrictive umask may have removed some existing access bits at
    // creation. Restore them before publishing the replacement.
    #[cfg(unix)]
    if let Some(mode) = mode {
        file.set_permissions(fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_keeps_the_previous_file_intact() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        publish_workspace_file(&path, b"previous report").unwrap();
        let previous = directory.path().join("previous.json");
        std::fs::hard_link(&path, &previous).unwrap();

        publish_workspace_file(&path, b"new report").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new report");
        assert_eq!(std::fs::read(&previous).unwrap(), b"previous report");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn replacement_leaves_an_open_reader_its_report() {
        use std::io::Read as _;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        publish_workspace_file(&path, b"previous report").unwrap();
        let mut reader = std::fs::File::open(&path).unwrap();

        publish_workspace_file(&path, b"new report").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new report");
        let mut previous = Vec::new();
        reader.read_to_end(&mut previous).unwrap();
        assert_eq!(previous, b"previous report");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacement_preserves_existing_access_mode() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        std::fs::write(&path, b"previous report").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();

        publish_workspace_file(&path, b"new report").unwrap();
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
        assert!(publish_workspace_file(&target, b"report").is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);

        let missing = directory.path().join("missing/report.json");
        assert_eq!(
            publish_workspace_file(&missing, b"report")
                .unwrap_err()
                .kind(),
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
            publish_workspace_file(&target, b"report")
                .unwrap_err()
                .kind(),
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

    #[test]
    fn publication_stays_in_the_opened_parent_when_its_name_is_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("workspace");
        let parent = root.join("sub");
        let moved = root.join("moved");
        std::fs::create_dir_all(&parent).unwrap();
        let scope = Scope::new(root, vec![]).unwrap();
        let destination = Destination::confined(&scope, &parent.join("report")).unwrap();
        // Windows refuses to rename a directory some filesystems hold open.
        if std::fs::rename(&parent, &moved).is_err() {
            return;
        }
        std::fs::create_dir(&parent).unwrap();

        destination.publish(b"report").unwrap();
        assert_eq!(std::fs::read(moved.join("report")).unwrap(), b"report");
        assert!(!parent.join("report").exists());
    }

    #[test]
    fn confined_publication_replaces_a_file_a_reader_holds_open() {
        use std::io::Read as _;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let report = root.join("report");
        std::fs::write(&report, b"previous report").unwrap();
        let mut reader = scope.open(&report, Access::Read, false).unwrap();

        let destination = Destination::confined(&scope, &report).unwrap();
        destination.publish(b"new report").unwrap();
        assert_eq!(std::fs::read(&report).unwrap(), b"new report");
        let mut previous = Vec::new();
        reader.read_to_end(&mut previous).unwrap();
        assert_eq!(previous, b"previous report");
    }

    #[cfg(unix)]
    #[test]
    fn confined_publication_refuses_a_late_fifo_without_blocking() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let report = root.join("report");
        let destination = Destination::confined(&scope, &report).unwrap();
        let status = std::process::Command::new("mkfifo")
            .arg(&report)
            .status()
            .unwrap();
        assert!(status.success());

        assert_eq!(
            destination.publish(b"report").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn confined_publication_refuses_a_linked_destination() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("workspace");
        std::fs::create_dir(&root).unwrap();
        let outside = base.join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let report = root.join("report");
        let destination = Destination::confined(&scope, &report).unwrap();
        std::os::unix::fs::symlink(&outside, &report).unwrap();

        assert_eq!(
            destination.publish(b"report").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    }
}
