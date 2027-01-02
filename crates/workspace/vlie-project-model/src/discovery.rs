// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Authorized, read-only workspace observations used for project discovery.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use vlie_core::path::CanonicalPathSource;
pub use vlie_core::path::DiskCanonicalPathSource as DiskPathIdentitySource;

/// Path identity observations. They derive names without granting access to
/// their contents. Consumers must still use the authorized file operations.
pub trait PathIdentitySource: CanonicalPathSource {
    /// The process working directory used for relative names.
    fn current_dir(&self) -> io::Result<PathBuf>;
    /// Make a path absolute without resolving its target.
    fn absolute(&self, path: &Path) -> io::Result<PathBuf> {
        if path.is_absolute() {
            Ok(path.to_path_buf())
        } else {
            Ok(self.current_dir()?.join(path))
        }
    }
    /// Whether a final entry is a symbolic link, including a dangling one.
    fn is_symlink(&self, path: &Path) -> bool;
    /// Read a final symbolic link's target spelling.
    fn read_link(&self, path: &Path) -> io::Result<PathBuf>;
    /// Whether an existing target is a directory.
    fn is_directory(&self, path: &Path) -> bool;
    /// The filesystem containing the target when the platform reports it.
    fn device_id(&self, path: &Path) -> Option<u64>;
}

impl PathIdentitySource for DiskPathIdentitySource {
    fn current_dir(&self) -> io::Result<PathBuf> {
        std::env::current_dir()
    }

    fn absolute(&self, path: &Path) -> io::Result<PathBuf> {
        std::path::absolute(path)
    }

    fn is_symlink(&self, path: &Path) -> bool {
        path.symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::read_link(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn device_id(&self, path: &Path) -> Option<u64> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(path).ok().map(|meta| meta.dev())
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            None
        }
    }
}

/// The workspace paths and file content that discovery may inspect.
/// A source enforces the same access boundary for every observation.
pub trait WorkspaceSource {
    /// Resolve a relative discovery starting point against this source's working directory.
    ///
    /// # Errors
    /// Returns an error if the working directory is unavailable.
    fn absolute_path(&self, path: &Path) -> io::Result<PathBuf>;
    /// Whether a path is within the accessible workspace scope.
    fn contains(&self, path: &Path) -> bool;
    /// Whether an accessible path names a regular file.
    fn is_file(&self, path: &Path) -> bool;
    /// Whether an accessible path names a directory.
    fn is_directory(&self, path: &Path) -> bool;
    /// The actual names in an accessible directory, preserving their case.
    fn names(&self, path: &Path) -> io::Result<Vec<OsString>>;
    /// Read an accessible regular file within the given size bound.
    fn read(&self, path: &Path, max_bytes: u64) -> io::Result<Vec<u8>>;
}

/// Discovery using the runtime's authorized filesystem operations.
pub struct DiskWorkspaceSource;

impl WorkspaceSource for DiskWorkspaceSource {
    fn absolute_path(&self, path: &Path) -> io::Result<PathBuf> {
        std::path::absolute(if path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            path
        })
    }

    fn contains(&self, path: &Path) -> bool {
        vlie_runtime::filesystem::workspace_contains(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        vlie_runtime::filesystem::workspace_file_exists(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        vlie_runtime::filesystem::workspace_directory_exists(path)
    }

    fn names(&self, path: &Path) -> io::Result<Vec<OsString>> {
        vlie_runtime::filesystem::read_directory(path)
            .map(|entries| entries.into_iter().map(|entry| entry.name).collect())
    }

    fn read(&self, path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
        crate::regular_file::read_workspace(path, max_bytes)
    }
}
