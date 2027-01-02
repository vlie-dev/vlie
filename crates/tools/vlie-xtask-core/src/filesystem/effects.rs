// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem effects of development tooling, independent of its decisions.

use std::fs;
use std::io;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use super::{OsFiles, ReadFileSystem};

/// The kind of a directory entry without following symbolic links.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A real directory.
    Directory,
    /// A symbolic link, including a dangling one.
    Symlink,
    /// Another kind of filesystem object.
    Other,
}

/// Filesystem operations used by development workflows.
/// Paths and I/O errors retain their platform representations.
pub trait FileSystem: ReadFileSystem {
    /// Returns the entry's kind without following its final symbolic link.
    ///
    /// # Errors
    /// The entry's metadata cannot be read.
    fn entry_kind(&self, path: &Path) -> io::Result<EntryKind>;

    /// Returns a path with aliases and symbolic links resolved.
    ///
    /// # Errors
    /// The path or one of its links cannot be resolved.
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;

    /// Returns the modification time without following the final symbolic link.
    ///
    /// # Errors
    /// The entry's modification time cannot be read.
    fn modified(&self, path: &Path) -> io::Result<SystemTime>;

    /// Returns the last access time without following the final symbolic link.
    ///
    /// # Errors
    /// The entry's access time cannot be read.
    fn accessed(&self, path: &Path) -> io::Result<SystemTime>;

    /// Reads all bytes of a regular file.
    ///
    /// # Errors
    /// The file cannot be read.
    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Creates a new directory whose parent exists.
    ///
    /// # Errors
    /// The directory already exists or cannot be created.
    fn create_dir(&mut self, path: &Path) -> io::Result<()>;

    /// Creates a directory and any absent ancestors.
    ///
    /// # Errors
    /// A directory or ancestor cannot be created.
    fn create_dir_all(&mut self, path: &Path) -> io::Result<()>;

    /// Writes a new or existing file whose parent exists.
    ///
    /// # Errors
    /// The file cannot be opened or written.
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Appends bytes to a file, creating it if needed; its parent must exist.
    ///
    /// # Errors
    /// The file cannot be opened or written.
    fn append(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Copies a regular file, preserving permissions.
    ///
    /// # Errors
    /// The source cannot be read or the destination cannot be written.
    fn copy_file(&mut self, source: &Path, destination: &Path) -> io::Result<()>;

    /// Copies a directory to an absent destination, following noncyclic links.
    ///
    /// # Errors
    /// The destination exists or overlaps the source, a link cycles, or copying fails.
    fn copy_tree(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        copy_directory(self, source, destination)
    }

    /// Removes a directory and all its descendants without following links.
    ///
    /// # Errors
    /// A directory or descendant cannot be removed.
    fn remove_tree(&mut self, path: &Path) -> io::Result<()>;

    /// Removes a file or symbolic link.
    ///
    /// # Errors
    /// The file or link cannot be removed.
    fn remove_file(&mut self, path: &Path) -> io::Result<()>;

    /// Moves an entry using the platform's rename operation.
    ///
    /// # Errors
    /// The filesystem rejects the rename.
    fn rename(&mut self, source: &Path, destination: &Path) -> io::Result<()>;

    /// Changes an entry's read-only status.
    ///
    /// # Errors
    /// The entry's permissions cannot be changed.
    fn set_readonly(&mut self, path: &Path, readonly: bool) -> io::Result<()>;

    /// Makes a regular file executable on systems with a permission bit.
    ///
    /// # Errors
    /// The file is missing, is not regular, or its mode cannot be changed.
    fn set_executable(&mut self, path: &Path) -> io::Result<()>;

    /// Whether this path resolves to an executable file.
    fn executable(&self, path: &Path) -> bool;
}

/// Resolves the path of a prospective entry, including aliases in the
/// existing prefix. Absent components can be followed by `..`, so resolve
/// the remaining components in order from the nearest existing ancestor.
pub(crate) fn resolve_for_creation<F: FileSystem + ?Sized>(
    files: &F,
    path: &Path,
) -> io::Result<PathBuf> {
    for ancestor in path.ancestors() {
        let existing = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        let mut resolved = match files.canonicalize(existing) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let suffix = path.strip_prefix(ancestor).map_err(io::Error::other)?;
        for component in suffix.components() {
            match component {
                Component::CurDir => continue,
                Component::ParentDir => {
                    if matches!(
                        resolved.components().next_back(),
                        Some(Component::Normal(_))
                    ) {
                        resolved.pop();
                    } else if !resolved.has_root() {
                        resolved.push("..");
                    }
                }
                Component::Normal(name) => {
                    resolved.push(name);
                    match files.canonicalize(&resolved) {
                        Ok(canonical) => resolved = canonical,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                }
                Component::Prefix(_) | Component::RootDir => {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
            }
        }
        return Ok(resolved);
    }
    Err(io::ErrorKind::NotFound.into())
}

/// Validates the actual source and destination locations before any copy can create a directory.
pub(crate) fn copy_locations<F: FileSystem + ?Sized>(
    files: &F,
    source: &Path,
    destination: &Path,
) -> io::Result<(PathBuf, PathBuf)> {
    match files.entry_kind(destination) {
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", destination.display()),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let source = files.canonicalize(source)?;
    if files.entry_kind(&source)? != EntryKind::Directory {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{} is not a directory", source.display()),
        ));
    }
    let destination_path = resolve_for_creation(files, destination)?;
    if destination_path.starts_with(&source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "copy destination {} is within the source",
                destination.display()
            ),
        ));
    }
    Ok((source, destination_path))
}

/// Copies a directory using only the filesystem's primitive operations.
/// The same traversal is used by native and in-memory filesystems.
///
/// # Errors
/// A destination exists or overlaps the source, a link cycles, or copying fails.
pub fn copy_directory<F: FileSystem + ?Sized>(
    files: &mut F,
    source: &Path,
    destination: &Path,
) -> io::Result<()> {
    let (source, destination_root) = copy_locations(files, source, destination)?;
    if let Some(parent) = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        files.create_dir_all(parent)?;
    }
    enum Work {
        Copy(PathBuf, PathBuf),
        Leave(PathBuf),
    }
    let mut active = std::collections::BTreeSet::new();
    let mut pending = vec![Work::Copy(source, destination.to_owned())];
    while let Some(work) = pending.pop() {
        let (source, destination) = match work {
            Work::Copy(source, destination) => (files.canonicalize(&source)?, destination),
            Work::Leave(path) => {
                active.remove(&path);
                continue;
            }
        };
        match files.entry_kind(&source)? {
            EntryKind::Directory => {
                if destination_root.starts_with(&source) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "copy destination {} is within a linked source directory {}",
                            destination_root.display(),
                            source.display()
                        ),
                    ));
                }
                if !active.insert(source.clone()) {
                    return Err(io::Error::other(format!(
                        "directory cycle at {}",
                        source.display()
                    )));
                }
                files.create_dir(&destination)?;
                let children = files.children(&source)?;
                // Leave after all its children have been traversed.
                pending.push(Work::Leave(source));
                for child in children {
                    let name = child.file_name().ok_or(io::ErrorKind::InvalidInput)?;
                    let target = destination.join(name);
                    pending.push(Work::Copy(child, target));
                }
            }
            EntryKind::File => files.copy_file(&source, &destination)?,
            EntryKind::Symlink | EntryKind::Other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{} is not a regular file or directory", source.display()),
                ));
            }
        }
    }
    Ok(())
}

impl FileSystem for OsFiles {
    fn entry_kind(&self, path: &Path) -> io::Result<EntryKind> {
        let kind = fs::symlink_metadata(path)?.file_type();
        Ok(if kind.is_file() {
            EntryKind::File
        } else if kind.is_dir() {
            EntryKind::Directory
        } else if kind.is_symlink() {
            EntryKind::Symlink
        } else {
            EntryKind::Other
        })
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        fs::symlink_metadata(path)?.modified()
    }

    fn accessed(&self, path: &Path) -> io::Result<SystemTime> {
        fs::symlink_metadata(path)?.accessed()
    }

    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn create_dir(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }

    fn append(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?
            .write_all(bytes)
    }

    fn copy_file(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        fs::copy(source, destination).map(|_| ())
    }

    fn remove_tree(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn rename(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        fs::rename(source, destination)
    }

    fn set_readonly(&mut self, path: &Path, readonly: bool) -> io::Result<()> {
        let mut permissions = fs::metadata(path)?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = permissions.mode();
            permissions.set_mode(if readonly {
                mode & !0o222
            } else {
                mode | 0o200
            });
        }
        #[cfg(not(unix))]
        permissions.set_readonly(readonly);
        fs::set_permissions(path, permissions)
    }

    fn set_executable(&mut self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if !fs::metadata(path)?.is_file() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "shell launchers need executable permissions",
            ))
        }
    }

    fn executable(&self, path: &Path) -> bool {
        super::super::process::is_executable(path)
    }
}

impl<F: FileSystem + ?Sized> ReadFileSystem for &mut F {
    fn read_text(&self, path: &Path) -> io::Result<String> {
        (**self).read_text(path)
    }
    fn children(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        (**self).children(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        (**self).is_dir(path)
    }
    fn file_len(&self, path: &Path) -> Option<u64> {
        (**self).file_len(path)
    }
}

impl<F: FileSystem + ?Sized> FileSystem for &mut F {
    fn entry_kind(&self, path: &Path) -> io::Result<EntryKind> {
        (**self).entry_kind(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        (**self).canonicalize(path)
    }
    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        (**self).modified(path)
    }
    fn accessed(&self, path: &Path) -> io::Result<SystemTime> {
        (**self).accessed(path)
    }
    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        (**self).read_bytes(path)
    }
    fn create_dir(&mut self, path: &Path) -> io::Result<()> {
        (**self).create_dir(path)
    }
    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        (**self).create_dir_all(path)
    }
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        (**self).write(path, bytes)
    }
    fn append(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        (**self).append(path, bytes)
    }
    fn copy_file(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        (**self).copy_file(source, destination)
    }
    fn copy_tree(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        (**self).copy_tree(source, destination)
    }
    fn remove_tree(&mut self, path: &Path) -> io::Result<()> {
        (**self).remove_tree(path)
    }
    fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        (**self).remove_file(path)
    }
    fn rename(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        (**self).rename(source, destination)
    }
    fn set_readonly(&mut self, path: &Path, readonly: bool) -> io::Result<()> {
        (**self).set_readonly(path, readonly)
    }
    fn set_executable(&mut self, path: &Path) -> io::Result<()> {
        (**self).set_executable(path)
    }
    fn executable(&self, path: &Path) -> bool {
        (**self).executable(path)
    }
}
