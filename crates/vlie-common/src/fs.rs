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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom};
    use std::sync::Barrier;

    #[test]
    fn atomic_replaces_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("record");
        write_atomic(&path, |file| file.write_all(b"old longer record")).unwrap();
        write_atomic(&path, |file| {
            file.write_all(b"nXw")?;
            assert_eq!(file.buffer(), b"nXw");
            file.seek(SeekFrom::Start(1))?;
            file.write_all(b"e")
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn atomic_writer_failure_preserves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        fs::write(&path, b"old").unwrap();
        let result = write_atomic(&path, |file| {
            file.write_all(b"partial")?;
            file.flush()?;
            Err::<(), _>(io::Error::other("writer failed"))
        });
        assert_eq!(result.unwrap_err().to_string(), "writer failed");
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn atomic_rename_failure_removes_the_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("directory");
        fs::create_dir(&path).unwrap();
        assert!(write_atomic(&path, |file| file.write_all(b"new")).is_err());
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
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

    #[test]
    fn atomic_concurrent_writers_publish_whole_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        let barrier = Barrier::new(2);
        std::thread::scope(|scope| {
            for byte in *b"ab" {
                let barrier = &barrier;
                let path = &path;
                scope.spawn(move || {
                    write_atomic(path, |file| {
                        file.write_all(&[byte; 4096])?;
                        barrier.wait();
                        file.write_all(&[byte; 4096])
                    })
                    .unwrap();
                });
            }
        });
        let bytes = fs::read(&path).unwrap();
        assert!(bytes == vec![b'a'; 8192] || bytes == vec![b'b'; 8192]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
