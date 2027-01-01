// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Atomic publication of standalone files.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A temporary path owned by this write until it is published.
struct PendingFile {
    path: PathBuf,
    published: bool,
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Write a complete replacement for a file using a unique sibling temporary
/// file, creating the parent directory if necessary. Concurrent writes publish
/// whole files. The buffered writer supports seeking. Its data is flushed
/// and the file synchronized before publication. On Unix the parent
/// directory is synchronized afterwards when supported and readable.
///
/// # Errors
///
/// Returns the writer's error or a filesystem error. Before rename, failure
/// leaves the target untouched and removes the temporary file. A directory
/// synchronization error after rename means the replacement is visible but its
/// durability is uncertain.
pub fn write_atomic<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), E>,
) -> Result<(), E> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("atomic write path has no parent directory"))?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    fs::create_dir_all(parent)?;
    let (mut pending, file) = loop {
        let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".vlie-atomic.{}.{seq}.tmp", std::process::id()));
        if temp.file_name() == path.file_name() {
            continue;
        }
        match OpenOptions::new().create_new(true).write(true).open(&temp) {
            Ok(file) => {
                break (
                    PendingFile {
                        path: temp,
                        published: false,
                    },
                    file,
                );
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let mut writer = BufWriter::new(file);
    write(&mut writer)?;
    writer.flush()?;
    writer.get_ref().sync_all()?;
    drop(writer);
    fs::rename(&pending.path, path)?;
    pending.published = true;
    #[cfg(unix)]
    sync_parent(parent)?;
    Ok(())
}

/// Synchronize the directory when the filesystem and permissions permit it.
/// Other I/O errors remain visible to callers.
#[cfg(unix)]
fn sync_parent(parent: &Path) -> io::Result<()> {
    let directory = match File::open(parent) {
        Ok(directory) => directory,
        Err(error)
            if error.kind() == io::ErrorKind::PermissionDenied
                || directory_sync_unsupported(&error) =>
        {
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    match directory.sync_all() {
        Err(error) if directory_sync_unsupported(&error) => Ok(()),
        result => result,
    }
}

#[cfg(unix)]
fn directory_sync_unsupported(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn atomic_directory_sync_only_ignores_unsupported_errors() {
        assert!(directory_sync_unsupported(&io::Error::from_raw_os_error(
            libc::EINVAL
        )));
        assert!(directory_sync_unsupported(&io::Error::from_raw_os_error(
            libc::ENOTSUP
        )));
        assert!(!directory_sync_unsupported(&io::Error::from_raw_os_error(
            libc::EIO
        )));
        assert!(!directory_sync_unsupported(&io::Error::from_raw_os_error(
            libc::EACCES
        )));
    }
}
