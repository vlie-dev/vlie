// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem authorization at the disk access boundary of daemon workers.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

#[path = "filesystem/publish.rs"]
mod publish;

#[cfg(unix)]
#[path = "filesystem/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "filesystem/windows.rs"]
mod platform;

pub use publish::publish_workspace_file;

/// What an opened handle is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    /// Read a regular file.
    Read,
    /// List or flush a directory.
    Directory,
    /// Look up names in a directory.
    Traverse,
    /// Observe a regular file or a directory.
    Inspect,
    /// Write a regular file that doesn't exist yet.
    CreateNew,
    /// Read and write a regular file, which is created if it is missing.
    Write,
}

/// A directory handle anchoring a filesystem grant.
struct Grant {
    path: PathBuf,
    handle: File,
}

impl Grant {
    fn new(path: PathBuf) -> io::Result<Self> {
        validate_absolute(&path)?;
        let handle = platform::open_root(&path)?;
        Ok(Self { path, handle })
    }
}

/// A filesystem scope rooted in opened workspace and library directories.
struct Scope {
    root: Grant,
    libraries: Vec<Grant>,
}

impl Scope {
    fn new(root: PathBuf, libraries: Vec<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            root: Grant::new(root)?,
            libraries: libraries
                .into_iter()
                .map(Grant::new)
                .collect::<io::Result<_>>()?,
        })
    }

    fn select(&self, path: &Path, workspace: bool) -> io::Result<(&Grant, PathBuf)> {
        if path.components().any(|part| {
            part == Component::ParentDir || matches!(part, Component::Normal(name) if name == "..")
        }) {
            return Err(invalid("parent traversal in filesystem request"));
        }
        let path = std::path::absolute(path)?;
        let grants =
            std::iter::once(&self.root).chain(self.libraries.iter().filter(|_| !workspace));
        for grant in grants {
            if let Some(relative) = platform::relative_to(&path, &grant.path) {
                return Ok((grant, relative));
            }
        }
        Err(denied(&path))
    }

    fn open(&self, path: &Path, access: Access, workspace: bool) -> io::Result<File> {
        let (grant, relative) = self.select(path, workspace)?;
        walk(&grant.handle, &relative, access)
    }

    /// The opened directory that holds `path`, and the name of `path` in it.
    fn parent(&self, path: &Path, workspace: bool) -> io::Result<(File, OsString)> {
        let (grant, relative) = self.select(path, workspace)?;
        let (parent, name) = split(&relative)?;
        Ok((
            walk(&grant.handle, parent, Access::Traverse)?,
            name.to_owned(),
        ))
    }
}

/// The directory that holds `path`, and the name of `path` in it.
fn split(path: &Path) -> io::Result<(&Path, &OsStr)> {
    path.parent()
        .zip(path.file_name())
        .ok_or_else(|| invalid("target has no file name"))
}

/// The names that lead from a directory to a path below it. Nothing but a
/// name leads down.
fn names(relative: &Path) -> impl Iterator<Item = io::Result<&OsStr>> {
    relative.components().map(|component| match component {
        Component::Normal(name) => Ok(name),
        _ => Err(invalid("invalid relative filesystem path")),
    })
}

/// Opens the path `relative` below `root`, each component through the handle
/// of the one before it.
fn walk(root: &File, relative: &Path, access: Access) -> io::Result<File> {
    let mut names = names(relative).peekable();
    if names.peek().is_none() && access == Access::Directory {
        return platform::reopen_directory(root);
    }
    let mut handle = root.try_clone()?;
    while let Some(name) = names.next() {
        let kind = if names.peek().is_some() {
            Access::Traverse
        } else {
            access
        };
        handle = platform::open_relative(&handle, name?, kind)?;
    }
    validate_type(&handle, access)?;
    Ok(handle)
}

fn validate_type(file: &File, access: Access) -> io::Result<()> {
    let metadata = file.metadata()?;
    let valid = match access {
        Access::Directory | Access::Traverse => metadata.is_dir(),
        Access::Inspect => metadata.is_dir() || metadata.is_file(),
        _ => metadata.is_file(),
    };
    if valid {
        Ok(())
    } else {
        Err(invalid("not the requested regular file or directory"))
    }
}

fn denied(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("path {} is outside the allowed roots", path.display()),
    )
}

fn open(path: &Path, access: Access, workspace: bool) -> io::Result<File> {
    if let Some(scope) = SCOPE.get() {
        scope.open(path, access, workspace)
    } else {
        platform::open_unconfined(path, access)
    }
}

/// Open a regular file for reading under the workspace or a library grant.
///
/// # Errors
/// Returns an error for an unauthorized path, nonregular file or failed open.
pub fn open_read(path: &Path) -> io::Result<File> {
    open(path, Access::Read, false)
}

/// Open a regular file without following its final symbolic link, including
/// in a standalone process. A confined worker also rejects linked parents.
///
/// # Errors
/// Returns an error for an unauthorized path, link or failed open.
pub fn open_read_no_follow(path: &Path) -> io::Result<File> {
    if let Some(scope) = SCOPE.get() {
        scope.open(path, Access::Read, false)
    } else {
        platform::open_no_follow(path)
    }
}

/// Open a regular file for reading under the workspace grant only.
///
/// # Errors
/// Returns an error for an unauthorized path, nonregular file or failed open.
pub fn open_workspace_read(path: &Path) -> io::Result<File> {
    open(path, Access::Read, true)
}

/// Open a directory under the workspace grant only.
///
/// # Errors
/// Returns an error for an unauthorized path, nondirectory or failed open.
pub fn open_workspace_directory(path: &Path) -> io::Result<File> {
    open(path, Access::Directory, true)
}

/// Open a regular file for reading and writing, creating it if absent.
/// Existing contents are preserved.
///
/// # Errors
/// Returns an error for an unauthorized path, nonregular file or failed open.
pub fn open_write(path: &Path) -> io::Result<File> {
    open(path, Access::Write, true)
}

/// Open a regular file beneath an already resolved canonical parent.
/// No component is followed if it has since become a symbolic link.
/// # Errors
/// Returns an error for an unauthorized path, link or failed open.
pub fn open_canonical_read(path: &Path) -> io::Result<File> {
    open_canonical(path, Access::Read)
}

/// Open or create a regular file beneath an already resolved canonical
/// parent, preserving its contents and refusing linked components.
/// # Errors
/// Returns an error for an unauthorized path, link or failed open.
pub fn open_canonical_write(path: &Path) -> io::Result<File> {
    open_canonical(path, Access::Write)
}

fn open_canonical(path: &Path, access: Access) -> io::Result<File> {
    if let Some(scope) = SCOPE.get() {
        scope.open(path, access, access == Access::Write)
    } else {
        let (parent, name) = split(path)?;
        validate_absolute(parent)?;
        let handle = platform::open_root(parent)?;
        platform::open_relative(&handle, name, access)
    }
}

/// Create a new regular file under the workspace grant, exclusively.
///
/// # Errors
/// Returns an error if the path exists, is unauthorized or cannot be opened.
pub fn create_new(path: &Path) -> io::Result<File> {
    open(path, Access::CreateNew, true)
}

/// The kind of an entry observed during an authorized directory listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory, excluding symbolic links and reparse points.
    Directory,
    /// A symbolic link, reparse point or other nonregular entry.
    Other,
}

/// A name and kind observed in an opened directory.
#[derive(Debug)]
pub struct DirectoryEntry {
    /// A single native filename.
    pub name: OsString,
    /// The observed kind.
    pub kind: EntryKind,
}

/// List the entries of an authorized directory. Entry kinds are observations;
/// a subsequent read or mutation must authorize its own handle.
///
/// # Errors
/// Returns an error when the directory cannot be opened or enumerated.
pub fn read_directory(path: &Path) -> io::Result<Vec<DirectoryEntry>> {
    if let Some(scope) = SCOPE.get() {
        platform::read_entries(&scope.open(path, Access::Directory, false)?)
    } else {
        list_directory(path)
    }
}

/// List the entries of a directory that needs no authorization.
pub(crate) fn list_directory(path: &Path) -> io::Result<Vec<DirectoryEntry>> {
    fs::read_dir(path)?
        .map(|entry| {
            let entry = entry?;
            let kind = entry.file_type()?;
            Ok(DirectoryEntry {
                name: entry.file_name(),
                kind: if kind.is_file() {
                    EntryKind::File
                } else if kind.is_dir() {
                    EntryKind::Directory
                } else {
                    EntryKind::Other
                },
            })
        })
        .collect()
}

/// Observe a regular file or directory under a workspace or library grant
/// through an authorized handle.
///
/// # Errors
/// Returns an error for an unauthorized, missing or nonregular path.
pub fn read_metadata(path: &Path) -> io::Result<Metadata> {
    open(path, Access::Inspect, false)?.metadata()
}

/// Observe a workspace regular file or directory through an authorized handle.
/// Missing paths return the operating system's error.
///
/// # Errors
/// Returns an error for an unauthorized, missing or nonregular path.
pub fn workspace_metadata(path: &Path) -> io::Result<Metadata> {
    open(path, Access::Inspect, true)?.metadata()
}

/// Validate an existing workspace path, or the nearest existing ancestor of
/// a missing path, during preflight. Mutations still authorize their handles.
///
/// # Errors
/// Returns an error when the requested path escapes the workspace grant or
/// a present component cannot be opened.
pub fn validate_workspace_target(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        probe(scope, path, true)?;
    }
    Ok(())
}

/// Test whether an authorized read path exists, including directories.
/// A missing component beneath a grant returns false.
///
/// # Errors
/// Returns an error if the path is outside the grants or cannot be opened.
pub fn read_path_exists(path: &Path) -> io::Result<bool> {
    if let Some(scope) = SCOPE.get() {
        probe(scope, path, false)
    } else {
        path.try_exists()
    }
}

/// Test whether a regular file or directory exists under the workspace grant.
/// When unconfined, uses `symlink_metadata` so broken symlinks report present
/// instead of absent.
///
/// # Errors
/// Returns an error when the path is refused or cannot be opened.
pub fn workspace_path_exists(path: &Path) -> io::Result<bool> {
    if let Some(scope) = SCOPE.get() {
        probe(scope, path, true)
    } else {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

/// Whether `path` lies under the workspace grant by its spelling, which is
/// always so in a standalone process. It ends an upward search at the
/// workspace root. It authorizes nothing: each file found is opened through
/// its own handle.
#[must_use]
pub fn workspace_contains(path: &Path) -> bool {
    SCOPE
        .get()
        .is_none_or(|scope| scope.select(path, true).is_ok())
}

/// Whether `path` names a regular file under the workspace grant. A confined
/// worker looks through an authorized handle, so a link names none. The
/// answer is an observation: reading the file authorizes its own handle.
#[must_use]
pub fn workspace_file_exists(path: &Path) -> bool {
    if SCOPE.get().is_some() {
        workspace_metadata(path).is_ok_and(|metadata| metadata.is_file())
    } else {
        path.is_file()
    }
}

/// Whether `path` names a directory under the workspace grant, seen as
/// [`workspace_file_exists`] sees a file.
#[must_use]
pub fn workspace_directory_exists(path: &Path) -> bool {
    if SCOPE.get().is_some() {
        workspace_metadata(path).is_ok_and(|metadata| metadata.is_dir())
    } else {
        path.is_dir()
    }
}

/// Whether a path below the grants exists, as a regular file or a directory.
fn probe(scope: &Scope, path: &Path, workspace: bool) -> io::Result<bool> {
    match scope.open(path, Access::Inspect, workspace) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Create a directory relative to its authorized workspace parent.
///
/// # Errors
/// Returns an error if the directory exists or cannot be created.
pub fn create_directory(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (parent, name) = scope.parent(path, true)?;
        platform::create_directory(&parent, &name).map(drop)
    } else {
        fs::create_dir(path)
    }
}

/// Create every missing directory component under the workspace grant.
///
/// # Errors
/// Returns an error when a component cannot be opened or created.
pub fn create_directories(path: &Path) -> io::Result<()> {
    let Some(scope) = SCOPE.get() else {
        return fs::create_dir_all(path);
    };
    let (grant, relative) = scope.select(path, true)?;
    let mut handle = grant.handle.try_clone()?;
    for name in names(&relative) {
        let name = name?;
        handle = match platform::open_relative(&handle, name, Access::Traverse) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match platform::create_directory(&handle, name) {
                    Ok(dir) => dir,
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        platform::open_relative(&handle, name, Access::Traverse)?
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };
    }
    Ok(())
}

/// Atomically replace a workspace file using authorized parent handles.
///
/// # Errors
/// Returns an error when either parent or the rename is refused.
pub fn rename_workspace_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (from_parent, from_name) = scope.parent(from, true)?;
        let (to_parent, to_name) = scope.parent(to, true)?;
        platform::rename_file(&from_parent, &from_name, &to_parent, &to_name)
    } else {
        platform::rename_unconfined(from, to)
    }
}

/// Atomically move a workspace file to a destination that must not already
/// exist, using authorized parent handles when confined.
///
/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] if `to` already exists, or another
/// I/O error if either parent or the move is refused.
pub fn rename_workspace_file_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (from_parent, from_name) = scope.parent(from, true)?;
        let (to_parent, to_name) = scope.parent(to, true)?;
        platform::rename_file_no_replace(&from_parent, &from_name, &to_parent, &to_name)
    } else {
        platform::rename_unconfined_no_replace(from, to)
    }
}

/// Remove a file relative to an authorized workspace parent.
///
/// # Errors
/// Returns an error if the file cannot be removed.
pub fn remove_file(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (parent, name) = scope.parent(path, true)?;
        platform::remove_entry(&parent, &name, false)
    } else {
        fs::remove_file(path)
    }
}

/// Remove an empty directory relative to an authorized workspace parent.
///
/// # Errors
/// Returns an error if the directory cannot be removed.
pub fn remove_directory(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (parent, name) = scope.parent(path, true)?;
        platform::remove_entry(&parent, &name, true)
    } else {
        fs::remove_dir(path)
    }
}

/// Remove a directory tree without traversing links under a workspace grant.
///
/// # Errors
/// Returns an error if the directory or a descendant cannot be removed.
pub fn remove_directory_tree(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (parent, name) = scope.parent(path, true)?;
        remove_tree(&parent, &name)
    } else {
        fs::remove_dir_all(path)
    }
}

fn remove_tree(parent: &File, name: &OsStr) -> io::Result<()> {
    struct Frame {
        name: OsString,
        directory: File,
        entries: std::vec::IntoIter<DirectoryEntry>,
    }
    let frame = |parent: &File, name: &OsStr| -> io::Result<Frame> {
        let directory = platform::open_relative(parent, name, Access::Directory)?;
        let entries = platform::read_entries(&directory)?.into_iter();
        Ok(Frame {
            name: name.to_owned(),
            directory,
            entries,
        })
    };
    let mut stack = vec![frame(parent, name)?];
    while let Some(mut current) = stack.pop() {
        if let Some(entry) = current.entries.next() {
            if entry.kind == EntryKind::Directory {
                let child = frame(&current.directory, &entry.name)?;
                stack.push(current);
                stack.push(child);
            } else {
                platform::remove_entry(&current.directory, &entry.name, false)?;
                stack.push(current);
            }
        } else {
            drop(current.directory);
            let parent = stack.last().map_or(parent, |frame| &frame.directory);
            platform::remove_entry(parent, &current.name, true)?;
        }
    }
    Ok(())
}

static SCOPE: OnceLock<Scope> = OnceLock::new();

/// Install the daemon-validated canonical workspace and read-only library grants for this worker.
/// Standalone and shared daemon processes never install a worker scope.
///
/// # Errors
/// Returns an error if a scope is already installed in this process.
pub fn install(root: PathBuf, libraries: Vec<PathBuf>) -> io::Result<()> {
    SCOPE
        .set(Scope::new(root, libraries)?)
        .map_err(|_| io::Error::other("filesystem scope already installed"))
}

/// Whether this process is a confined daemon worker.
pub fn is_confined() -> bool {
    SCOPE.get().is_some()
}

fn validate_absolute(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(invalid(format!("invalid absolute path {}", path.display())));
    }
    Ok(())
}

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason.into())
}
