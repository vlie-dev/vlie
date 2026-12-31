// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use rustix::fs::{Mode, OFlags, open, openat};

use super::{Access, validate_type, walk};

fn flags(access: Access) -> OFlags {
    OFlags::CLOEXEC
        | OFlags::NONBLOCK
        | OFlags::NOCTTY
        | match access {
            Access::Read => OFlags::RDONLY,
            Access::Directory => OFlags::RDONLY | OFlags::DIRECTORY,
            Access::Traverse => traverse_flags(),
            Access::Inspect => inspect_flags(),
            Access::Write => OFlags::RDWR | OFlags::CREATE,
            Access::CreateNew => OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
        }
}

// Directory traversal needs search permission, including on an ancestor
// whose contents the worker has no permission to list.
#[cfg(target_os = "linux")]
fn traverse_flags() -> OFlags {
    OFlags::PATH | OFlags::DIRECTORY
}

#[cfg(target_vendor = "apple")]
fn traverse_flags() -> OFlags {
    OFlags::from_bits_retain(libc::O_SEARCH as _) | OFlags::DIRECTORY
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn traverse_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY
}

#[cfg(target_os = "linux")]
fn inspect_flags() -> OFlags {
    OFlags::PATH
}

#[cfg(target_vendor = "apple")]
fn inspect_flags() -> OFlags {
    OFlags::from_bits_retain(libc::O_EVTONLY as _)
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn inspect_flags() -> OFlags {
    OFlags::RDONLY
}

pub(super) fn open_root(path: &Path) -> io::Result<File> {
    let root = open("/", flags(Access::Traverse), Mode::empty())?;
    walk(
        &File::from(root),
        path.strip_prefix("/").map_err(io::Error::other)?,
        Access::Traverse,
    )
}

/// Reopen the pinned directory itself with enumeration and flush rights.
pub(super) fn reopen_directory(directory: &File) -> io::Result<File> {
    open_at(directory, OsStr::new("."), Access::Directory)
}

pub(super) fn relative_to(path: &Path, root: &Path) -> Option<PathBuf> {
    path.strip_prefix(root).ok().map(Path::to_path_buf)
}

pub(super) fn open_relative(parent: &File, name: &OsStr, access: Access) -> io::Result<File> {
    use rustix::fs::{AtFlags, FileType, statat};
    match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(metadata) => {
            let kind = FileType::from_raw_mode(metadata.st_mode);
            if kind == FileType::Symlink {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "symbolic links are refused",
                ));
            }
            if access != Access::CreateNew
                && kind != FileType::RegularFile
                && kind != FileType::Directory
            {
                return Err(super::invalid("not a regular file or directory"));
            }
            if access == Access::Inspect && kind == FileType::Directory {
                return open_at(parent, name, Access::Traverse);
            }
        }
        Err(error) if error == rustix::io::Errno::NOENT => {}
        Err(error) => return Err(error.into()),
    }
    open_at(parent, name, access)
}

pub(super) fn open_at(parent: &File, name: &OsStr, access: Access) -> io::Result<File> {
    let file = openat(
        parent,
        name,
        flags(access) | OFlags::NOFOLLOW,
        Mode::from_bits_truncate(0o666),
    )
    .map_err(|error| {
        if error == rustix::io::Errno::LOOP {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "symbolic links are refused",
            )
        } else {
            error.into()
        }
    })?;
    let file = File::from(file);
    validate_type(&file, access)?;
    Ok(file)
}

/// Create `name` exclusively with at most `mode`, less the umask.
pub(super) fn create_file(parent: &File, name: &OsStr, mode: Option<u32>) -> io::Result<File> {
    // The nine permission bits fit `mode_t`, which is 16 bits on macOS.
    let mode = mode.map_or(0o666, |mode| mode & 0o777);
    let file = openat(
        parent,
        name,
        flags(Access::CreateNew) | OFlags::NOFOLLOW,
        Mode::from_bits_truncate(mode as _),
    )?;
    Ok(File::from(file))
}

pub(super) fn open_unconfined(path: &Path, mut access: Access) -> io::Result<File> {
    if access != Access::CreateNew {
        match path.metadata() {
            Ok(metadata) if !metadata.is_file() && !metadata.is_dir() => {
                return Err(super::invalid("not a regular file or directory"));
            }
            Ok(metadata) if access == Access::Inspect && metadata.is_dir() => {
                access = Access::Traverse;
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound && access == Access::Write => {}
            Err(error) => return Err(error),
        }
    }
    let file = File::from(open(path, flags(access), Mode::from_bits_truncate(0o666))?);
    validate_type(&file, access)?;
    Ok(file)
}

pub(super) fn read_entries(directory: &File) -> io::Result<Vec<super::DirectoryEntry>> {
    use super::{DirectoryEntry, EntryKind};
    use rustix::fs::{AtFlags, Dir, FileType, statat};
    use std::os::unix::ffi::OsStrExt;

    let mut entries = Vec::new();
    for entry in Dir::read_from(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let kind = if entry.file_type() == FileType::Unknown {
            FileType::from_raw_mode(statat(directory, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
        } else {
            entry.file_type()
        };
        entries.push(DirectoryEntry {
            name: OsStr::from_bytes(name.to_bytes()).to_owned(),
            kind: match kind {
                FileType::RegularFile => EntryKind::File,
                FileType::Directory => EntryKind::Directory,
                _ => EntryKind::Other,
            },
        });
    }
    Ok(entries)
}

pub(super) fn create_directory(parent: &File, name: &OsStr) -> io::Result<File> {
    rustix::fs::mkdirat(parent, name, Mode::from_bits_truncate(0o777))?;
    open_relative(parent, name, Access::Traverse)
}

pub(super) fn rename_file(
    from: &File,
    from_name: &OsStr,
    to: &File,
    to_name: &OsStr,
) -> io::Result<()> {
    // Check present endpoints for links. renameat itself never follows the
    // final name, even if a concurrent replacement occurs after this check.
    open_relative(from, from_name, Access::Read)?;
    match open_relative(to, to_name, Access::Read) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    rustix::fs::renameat(from, from_name, to, to_name)?;
    Ok(())
}

pub(super) fn rename_file_no_replace(
    from: &File,
    from_name: &OsStr,
    to: &File,
    to_name: &OsStr,
) -> io::Result<()> {
    open_relative(from, from_name, Access::Read)?;
    match rustix::fs::linkat(from, from_name, to, to_name, rustix::fs::AtFlags::empty()) {
        Ok(()) => {
            if let Err(err) = remove_entry(from, from_name, false) {
                if let Err(cleanup_err) = remove_entry(to, to_name, false) {
                    return Err(io::Error::new(
                        err.kind(),
                        format!(
                            "failed to remove move source ({err}) and failed to clean up linked target ({cleanup_err})"
                        ),
                    ));
                }
                return Err(err);
            }
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        Err(rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::XDEV) => {
            rename_exclusive(from, from_name, to, to_name)
        }
        Err(err) => Err(err.into()),
    }
}

/// A filesystem that cannot link a file may support an exclusive rename.
/// The destination check must be part of the rename itself.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
pub(super) fn rename_exclusive(
    from: impl rustix::fd::AsFd,
    from_name: impl rustix::path::Arg,
    to: impl rustix::fd::AsFd,
    to_name: impl rustix::path::Arg,
) -> io::Result<()> {
    rustix::fs::renameat_with(
        from,
        from_name,
        to,
        to_name,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    Ok(())
}

pub(super) fn rename_unconfined(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

pub(super) fn rename_unconfined_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            if let Err(err) = std::fs::remove_file(from) {
                if let Err(cleanup_err) = std::fs::remove_file(to) {
                    return Err(io::Error::new(
                        err.kind(),
                        format!(
                            "failed to remove move source {} ({err}) and failed to clean up \
                             linked target {} ({cleanup_err})",
                            from.display(),
                            to.display()
                        ),
                    ));
                }
                return Err(err);
            }
            Ok(())
        }
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::CrossesDevices
            ) =>
        {
            rename_exclusive(rustix::fs::CWD, from, rustix::fs::CWD, to)
        }
        Err(err) => Err(err),
    }
}

pub(super) fn remove_entry(parent: &File, name: &OsStr, directory: bool) -> io::Result<()> {
    // unlinkat removes the named entry without following its final link.
    // In particular, cleanup need not open a FIFO, socket or symlink.
    let flags = if directory {
        rustix::fs::AtFlags::REMOVEDIR
    } else {
        rustix::fs::AtFlags::empty()
    };
    rustix::fs::unlinkat(parent, name, flags)?;
    Ok(())
}

pub(super) fn open_no_follow(path: &Path) -> io::Result<File> {
    if !path.symlink_metadata()?.is_file() {
        return Err(super::invalid("not a regular file"));
    }
    let file = File::from(open(
        path,
        flags(Access::Read) | OFlags::NOFOLLOW,
        Mode::empty(),
    )?);
    validate_type(&file, Access::Read)?;
    Ok(file)
}
