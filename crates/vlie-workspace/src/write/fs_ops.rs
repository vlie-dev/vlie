// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Low-level atomic filesystem primitives for [`crate::write`]: sibling
//! temporary paths, encoding-aware hashing and round-trip encoding, exclusive
//! file creation, atomic renames with Windows `MOVEFILE_WRITE_THROUGH` and
//! sharing-violation retries, and Unix directory flushes.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
#[cfg(any(windows, test))]
use std::thread;
#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

use vlie_common::ContentHash;
use vlie_vfs::{EditableSource, SourceEncoding};

/// How long Windows retries a rename that hits `ERROR_SHARING_VIOLATION`.
#[cfg(windows)]
pub(crate) const SHARING_VIOLATION_TIMEOUT: Duration = Duration::from_secs(2);

/// Pause between Windows sharing-violation retry attempts.
#[cfg(windows)]
pub(crate) const SHARING_VIOLATION_POLL: Duration = Duration::from_millis(25);

/// Windows `ERROR_SHARING_VIOLATION` raw OS error code (32).
#[cfg(any(windows, test))]
const ERROR_SHARING_VIOLATION: i32 = 32;

/// Compute the sibling temporary path `.<name>.vlie-tmp` for `target`.
pub(crate) fn sibling_temp_path(target: &Path) -> io::Result<PathBuf> {
    let file_name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no file name: {}", target.display()),
        )
    })?;
    let mut tmp_name = OsString::from(".");
    tmp_name.push(file_name);
    tmp_name.push(".vlie-tmp");
    Ok(target.with_file_name(tmp_name))
}

/// Compute a sibling temporary path `.<name>.vlie-restore-tmp` used when
/// restoring a backup copy so it never collides with a leftover write temp.
fn sibling_restore_temp_path(target: &Path) -> io::Result<PathBuf> {
    let file_name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no file name: {}", target.display()),
        )
    })?;
    let mut tmp_name = OsString::from(".");
    tmp_name.push(file_name);
    tmp_name.push(".vlie-restore-tmp");
    Ok(target.with_file_name(tmp_name))
}

/// Read a file through `vlie_vfs::read_bytes` and compute its content hash
/// under `encoding`, matching `DiskReader::read` (including BOM handling),
/// falling back to raw bytes when the file cannot be decoded cleanly.
pub(crate) fn hash_file_on_disk(path: &Path, encoding: &SourceEncoding) -> io::Result<ContentHash> {
    vlie_common::filesystem::check_read(path)?;
    let bytes = vlie_vfs::read_bytes(path)?;
    Ok(hash_bytes_with_encoding(&bytes, encoding))
}

/// Hash `bytes` decoded with `encoding`, matching `DiskReader::read`.
pub(crate) fn hash_bytes_with_encoding(bytes: &[u8], encoding: &SourceEncoding) -> ContentHash {
    let decoded = encoding.decode(bytes);
    if decoded.undecodable.is_some() {
        ContentHash::of_bytes(bytes)
    } else {
        ContentHash::of(&decoded.text)
    }
}

/// Encode `new_text` for replacing `path`, preserving `path`'s original disk
/// encoding and byte order mark via [`EditableSource`].
pub(crate) fn encode_replacement(
    path: &Path,
    encoding: &SourceEncoding,
    new_text: &str,
) -> io::Result<Vec<u8>> {
    vlie_common::filesystem::check_read(path)?;
    let orig_bytes = vlie_vfs::read_bytes(path)?;
    let editable = EditableSource::decode(encoding.clone(), &orig_bytes)?;
    editable.encode(new_text)
}

/// Encode `text` for a brand-new file using `encoding`.
pub(crate) fn encode_create(encoding: &SourceEncoding, text: &str) -> io::Result<Vec<u8>> {
    EditableSource::for_new(encoding.clone())?.encode(text)
}

/// If `path` is a symbolic link, return its link target; otherwise `Ok(None)`.
/// Returns `Ok(None)` if `path` does not exist.
pub(crate) fn symlink_target(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Ok(Some(fs::read_link(path)?)),
        Ok(_) => Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Open a brand-new sibling temporary file with `create_new(true)` so an
/// existing file at `temp_path` is never overwritten.
pub(crate) fn open_exclusive_temp(temp_path: &Path) -> io::Result<File> {
    vlie_common::filesystem::check_workspace(temp_path)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)
}

/// Write `bytes` to an already-opened temporary file with `permissions` and
/// flush it to disk.
pub(crate) fn write_and_sync_temp(
    file: &mut File,
    bytes: &[u8],
    permissions: &Permissions,
) -> io::Result<()> {
    file.set_permissions(permissions.clone())?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// Open a brand-new target file with `create_new(true)` semantics (`REQ-0677`).
pub(crate) fn open_create_new(path: &Path) -> io::Result<File> {
    vlie_common::filesystem::check_workspace(path)?;
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// Write `bytes` to an already-opened file and flush it to disk.
pub(crate) fn write_and_sync(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// Atomically replace `to` with `from`.
///
/// On Unix this calls `std::fs::rename` (the caller flushes each touched
/// directory afterwards). On Windows this calls `MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` and retries for up to
/// two seconds on `ERROR_SHARING_VIOLATION`.
pub(crate) fn atomic_rename(from: &Path, to: &Path) -> io::Result<()> {
    vlie_common::filesystem::check_workspace(from)?;
    vlie_common::filesystem::check_workspace(to)?;
    platform_rename(from, to)
}

#[cfg(unix)]
fn platform_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn platform_rename(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let from_wide: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_wide: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;

    retry_on_sharing_violation(
        || {
            // SAFETY: both pointers are NUL-terminated UTF-16 slices that
            // remain valid for the duration of the synchronous Win32 call.
            let ok = unsafe { MoveFileExW(from_wide.as_ptr(), to_wide.as_ptr(), flags) };
            if ok != 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        },
        SHARING_VIOLATION_TIMEOUT,
        SHARING_VIOLATION_POLL,
    )
}

#[cfg(not(any(unix, windows)))]
fn platform_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

/// Retry `op` while it fails with `ERROR_SHARING_VIOLATION`, up to `timeout`.
#[cfg(any(windows, test))]
pub(crate) fn retry_on_sharing_violation<F>(
    mut op: F,
    timeout: Duration,
    poll: Duration,
) -> io::Result<()>
where
    F: FnMut() -> io::Result<()>,
{
    let deadline = Instant::now() + timeout;
    loop {
        match op() {
            Ok(()) => return Ok(()),
            Err(err) if err.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                let now = Instant::now();
                if now >= deadline {
                    return Err(err);
                }
                let remaining = deadline.saturating_duration_since(now);
                thread::sleep(poll.min(remaining));
            }
            Err(err) => return Err(err),
        }
    }
}

/// Flush a directory's metadata on Unix so completed renames, creates, and
/// deletes are durable. No-op on Windows, where `MOVEFILE_WRITE_THROUGH`
/// flushes each rename directly.
#[cfg(unix)]
pub(crate) fn flush_dir(dir: &Path) -> io::Result<()> {
    vlie_common::filesystem::check_workspace(dir)?;
    let handle = OpenOptions::new().read(true).open(dir)?;
    handle.sync_all()
}

/// No-op on non-Unix platforms (Windows uses `MOVEFILE_WRITE_THROUGH`).
#[cfg(not(unix))]
pub(crate) fn flush_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Copy `backup` to `target` via a sibling temp file and atomic rename so a
/// backup restore never leaves a truncated target file on disk.
pub(crate) fn restore_copy(backup: &Path, target: &Path) -> io::Result<()> {
    vlie_common::filesystem::check_read(backup)?;
    vlie_common::filesystem::check_workspace(target)?;
    let bytes = vlie_vfs::read_bytes(backup)?;
    let perms = fs::metadata(backup)?.permissions();
    if let Some(parent) = target.parent()
        && !parent.exists()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp = sibling_restore_temp_path(target)?;
    let _ = fs::remove_file(&tmp);
    let mut file = open_exclusive_temp(&tmp)?;
    if let Err(err) = write_and_sync_temp(&mut file, &bytes, &perms) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    drop(file);
    if let Err(err) = atomic_rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_violation_retries_until_success() {
        let mut attempts = 0;
        let result = retry_on_sharing_violation(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
                } else {
                    Ok(())
                }
            },
            Duration::from_millis(200),
            Duration::from_millis(5),
        );
        assert!(result.is_ok());
        assert_eq!(attempts, 3);
    }

    #[test]
    fn sharing_violation_stops_after_timeout() {
        let mut attempts = 0;
        let result = retry_on_sharing_violation(
            || {
                attempts += 1;
                Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
            },
            Duration::from_millis(30),
            Duration::from_millis(5),
        );
        let err = result.unwrap_err();
        assert_eq!(err.raw_os_error(), Some(ERROR_SHARING_VIOLATION));
        assert!(attempts >= 2, "expected retries, got {attempts}");
    }

    #[test]
    fn non_sharing_error_returns_immediately() {
        let mut attempts = 0;
        let result = retry_on_sharing_violation(
            || {
                attempts += 1;
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
            },
            Duration::from_millis(200),
            Duration::from_millis(5),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(attempts, 1);
    }
}
