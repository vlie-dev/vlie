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

/// A destination whose parent is held open throughout publication.
pub struct Destination {
    parent: Parent,
    name: OsString,
}

impl Destination {
    pub fn confined(scope: &Scope, path: &Path) -> io::Result<Self> {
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

    pub fn publish(&self, payload: &[u8]) -> io::Result<()> {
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
