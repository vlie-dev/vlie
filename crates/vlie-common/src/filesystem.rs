// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem authorization at the disk access boundary of daemon workers.

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

#[cfg(unix)]
#[path = "filesystem/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "filesystem/windows.rs"]
mod platform;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Directory,
    Traverse,
    Inspect,
    CreateNew,
    Write,
}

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
        if matches!(access, Access::Write | Access::CreateNew) {
            let (parent, name) = self.parent(path, workspace)?;
            return platform::open_relative(&parent, &name, access);
        }
        let (grant, relative) = self.select(path, workspace)?;
        walk(&grant.handle, &relative, access)
    }

    fn parent(&self, path: &Path, workspace: bool) -> io::Result<(File, std::ffi::OsString)> {
        let (grant, relative) = self.select(path, workspace)?;
        let name = relative
            .file_name()
            .ok_or_else(|| invalid("target has no file name"))?;
        let parent = relative
            .parent()
            .ok_or_else(|| invalid("target has no parent"))?;
        Ok((
            walk(&grant.handle, parent, Access::Traverse)?,
            name.to_owned(),
        ))
    }
}

fn walk(root: &File, relative: &Path, access: Access) -> io::Result<File> {
    if relative.as_os_str().is_empty() && access == Access::Directory {
        return platform::reopen_directory(root);
    }
    let mut handle = root.try_clone()?;
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(invalid("invalid relative filesystem path"));
        };
        let kind = if components.peek().is_some() {
            Access::Traverse
        } else {
            access
        };
        handle = platform::open_relative(&handle, name, kind)?;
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

/// Open a directory under the workspace or a library grant.
///
/// # Errors
/// Returns an error for an unauthorized path, nondirectory or failed open.
pub fn open_directory(path: &Path) -> io::Result<File> {
    open(path, Access::Directory, false)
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
        let parent = path
            .parent()
            .ok_or_else(|| invalid("missing file parent"))?;
        let name = path
            .file_name()
            .ok_or_else(|| invalid("missing file name"))?;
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
    if SCOPE.get().is_some() {
        platform::read_entries(&open_directory(path)?)
    } else {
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

fn probe(scope: &Scope, path: &Path, workspace: bool) -> io::Result<bool> {
    let (grant, relative) = scope.select(path, workspace)?;
    let mut handle = grant.handle.try_clone()?;
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(invalid("invalid relative filesystem path"));
        };
        let access = if components.peek().is_some() {
            Access::Traverse
        } else {
            Access::Inspect
        };
        let result = platform::open_relative(&handle, name, access);
        match result {
            Ok(file) => handle = file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Create a directory relative to its authorized workspace parent.
///
/// # Errors
/// Returns an error if the directory exists or cannot be created.
pub fn create_directory(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let (parent, name) = scope.parent(path, true)?;
        platform::create_directory(&parent, &name)?;
        Ok(())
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
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(invalid("invalid relative filesystem path"));
        };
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

fn remove_tree(parent: &File, name: &std::ffi::OsStr) -> io::Result<()> {
    struct Frame {
        name: OsString,
        directory: File,
        entries: std::vec::IntoIter<DirectoryEntry>,
    }
    let frame = |parent: &File, name: &std::ffi::OsStr| -> io::Result<Frame> {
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

/// Check a request-derived filesystem read immediately before opening the path.
///
/// # Errors
/// Returns an error when the target cannot be resolved under the worker's authorized roots.
pub fn check_read(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let target = canonical_target(&std::path::absolute(path)?)?;
        require_under(
            &target,
            std::iter::once(scope.root.path.as_path())
                .chain(scope.libraries.iter().map(|grant| grant.path.as_path())),
        )?;
    }
    Ok(())
}

/// Check a request-derived filesystem write or configuration lookup under the workspace root.
///
/// # Errors
/// Returns an error when the target is outside the configured workspace.
pub fn check_workspace(path: &Path) -> io::Result<()> {
    if let Some(scope) = SCOPE.get() {
        let target = canonical_target(&std::path::absolute(path)?)?;
        require_under(&target, std::iter::once(scope.root.path.as_path()))?;
    }
    Ok(())
}

/// Whether this process is a confined daemon worker.
pub fn is_confined() -> bool {
    SCOPE.get().is_some()
}

/// Resolve a target even if the final file or directory has yet to be created.
/// Existing symbolic links, including dangling links, must resolve successfully.
///
/// # Errors
/// Returns the filesystem error or rejects a nonabsolute path.
pub fn canonical_target(path: &Path) -> io::Result<PathBuf> {
    validate_absolute(path)?;
    let mut existing = path;
    let mut missing = Vec::new();
    loop {
        match existing.canonicalize() {
            Ok(mut canonical) => {
                canonical.extend(missing.into_iter().rev());
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match existing.symlink_metadata() {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => return Err(error),
                }
                missing.push(
                    existing
                        .file_name()
                        .ok_or_else(|| invalid("unresolved path"))?,
                );
                existing = existing
                    .parent()
                    .ok_or_else(|| invalid("unresolved path"))?;
            }
            Err(error) => return Err(error),
        }
    }
}

/// Require a canonical target to reside under one of the canonical roots.
///
/// # Errors
/// Returns permission denied if no root contains the target.
pub fn require_under<'a>(path: &Path, roots: impl IntoIterator<Item = &'a Path>) -> io::Result<()> {
    if roots.into_iter().any(|root| path.starts_with(root)) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("path {} is outside the allowed roots", path.display()),
        ))
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn authorized_handles_select_and_keep_the_open_object() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let path = root.join("source");
        let mut writer = scope.open(&path, Access::CreateNew, true).unwrap();
        writer.write_all(b"first").unwrap();
        drop(writer);
        let mut reader = scope.open(&path, Access::Read, false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let recreated = std::fs::write(&path, b"second");
        #[cfg(unix)]
        recreated.as_ref().unwrap();
        #[cfg(windows)]
        if let Err(error) = &recreated {
            // Filesystems without POSIX delete semantics retain a
            // delete-pending name until the last handle closes.
            assert!(
                matches!(error.raw_os_error(), Some(5 | 32 | 303)),
                "{error}"
            );
        }
        let mut bytes = String::new();
        reader.read_to_string(&mut bytes).unwrap();
        assert_eq!(bytes, "first");
        drop(reader);
        if recreated.is_err() {
            std::fs::write(&path, b"second").unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert!(scope.open(&path, Access::CreateNew, true).is_err());
        assert!(scope.open(&path, Access::Directory, false).is_err());
        assert!(scope.open(&root, Access::Read, false).is_err());
        let directory = scope.open(&root, Access::Directory, false).unwrap();
        assert!(
            platform::read_entries(&directory)
                .unwrap()
                .iter()
                .any(|entry| entry.name == "source")
        );
        let absent = root.join("absent");
        scope
            .open(&absent, Access::Write, true)
            .unwrap()
            .write_all(b"write")
            .unwrap();
        assert_eq!(std::fs::read(&absent).unwrap(), b"write");
    }

    #[cfg(windows)]
    #[test]
    fn authorized_handles_reject_windows_named_pipe_and_device() {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};

        let name = format!(r"\\.\pipe\vlie-filesystem-test-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: the name is NUL-terminated and the optional security
        // attributes pointer is null. The returned handle is owned below.
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_WAIT,
                1,
                4096,
                4096,
                0,
                std::ptr::null(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        // SAFETY: CreateNamedPipeW succeeded and transferred ownership.
        let _server = unsafe { File::from_raw_handle(handle) };
        assert!(open_read(Path::new(&name)).is_err());
        assert!(open_read(Path::new("NUL")).is_err());
    }

    #[test]
    fn authorized_handles_reject_replaced_components() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let workspace = root.join("workspace");
        let outside = root.join("outside");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let scope = Scope::new(workspace.clone(), vec![]).unwrap();
        let parent = workspace.join("sub");
        std::fs::create_dir(&parent).unwrap();
        let target = parent.join("source");
        std::fs::write(&target, b"inside").unwrap();
        std::fs::write(outside.join("source"), b"outside").unwrap();
        let (grant, relative) = scope.select(&target, false).unwrap();
        std::fs::remove_dir_all(&parent).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &parent).unwrap();
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(temp.path().join("workspace").join("sub"))
                .arg(temp.path().join("outside"))
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert!(walk(&grant.handle, &relative, Access::Read).is_err());
        assert!(
            scope
                .open(&parent.join("new"), Access::CreateNew, true)
                .is_err()
        );
        assert!(!outside.join("new").exists());
    }

    #[test]
    fn authorized_handles_reject_parent_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("workspace");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("source"), b"inside").unwrap();
        std::fs::write(base.join("outside"), b"outside").unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();

        // Preserve the literal parent component even in Windows verbatim
        // paths, where PathBuf::join normalizes parent traversal.
        let with_parent = |suffix: &str| {
            let mut path = root.as_os_str().to_os_string();
            path.push(std::path::MAIN_SEPARATOR_STR);
            path.push(suffix.replace('/', std::path::MAIN_SEPARATOR_STR));
            PathBuf::from(path)
        };
        for path in [with_parent("sub/../source"), with_parent("../outside")] {
            assert_eq!(
                scope.open(&path, Access::Read, false).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
            );
            assert_eq!(
                probe(&scope, &path, false).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
            );
        }
        let absent = with_parent("sub/../new");
        assert!(scope.open(&absent, Access::CreateNew, true).is_err());
        assert!(!root.join("new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn authorized_handles_traverse_search_only_directories() {
        use std::os::unix::fs::PermissionsExt;

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let ancestor = temp.path().canonicalize().unwrap().join("ancestor");
        let root = ancestor.join("workspace");
        let nested = root.join("search-only");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("source"), b"inside").unwrap();
        let _ancestor_mode = RestoreMode(ancestor.clone());
        let _nested_mode = RestoreMode(nested.clone());
        for path in [&ancestor, &nested] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o311)).unwrap();
        }

        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let path = nested.join("source");
        let mut bytes = Vec::new();
        scope
            .open(&path, Access::Read, false)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, b"inside");
        assert!(probe(&scope, &path, false).unwrap());
        assert!(probe(&scope, &nested, false).unwrap());
        let new = nested.join("new");
        scope
            .open(&new, Access::CreateNew, true)
            .unwrap()
            .write_all(b"new")
            .unwrap();
        assert_eq!(std::fs::read(&new).unwrap(), b"new");
        let root_directory = scope.open(&root, Access::Directory, false).unwrap();
        assert!(
            platform::read_entries(&root_directory)
                .unwrap()
                .iter()
                .any(|entry| entry.name == "search-only")
        );
    }

    #[test]
    fn authorized_cleanup_unlinks_special_entries_without_following_them() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("workspace");
        let outside = base.join("outside");
        let run = root.join("run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let marker = outside.join("keep");
        std::fs::write(&marker, b"outside").unwrap();
        let backup = run.join("backup");
        std::fs::write(&backup, b"backup").unwrap();
        let mut permissions = backup.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&backup, permissions).unwrap();
        let link = run.join("link");
        #[cfg(unix)]
        {
            use std::ffi::CString;
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::net::UnixListener;

            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let fifo = CString::new(run.join("fifo").as_os_str().as_bytes()).unwrap();
            // SAFETY: the path is a live NUL-terminated string.
            assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
            let _socket = UnixListener::bind(run.join("socket")).unwrap();
        }
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(temp.path().join("workspace").join("run").join("link"))
                .arg(temp.path().join("outside"))
                .status()
                .unwrap();
            assert!(status.success());
        }
        assert!(link.exists());
        let scope = Scope::new(root, vec![]).unwrap();
        let (parent, name) = scope.parent(&run, true).unwrap();
        remove_tree(&parent, &name).unwrap();
        assert!(!run.exists());
        assert_eq!(std::fs::read(marker).unwrap(), b"outside");
    }

    #[cfg(unix)]
    #[test]
    fn authorized_handles_reject_fifo_and_socket_after_parent_lookup() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::net::UnixListener;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let path = root.join("source");
        std::fs::write(&path, b"inside").unwrap();
        let (parent, name) = scope.parent(&path, false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let fifo = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: the path is a live NUL-terminated string.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(platform::open_relative(&parent, &name, Access::Read).is_err());
        assert!(probe(&scope, &path, false).is_err());
        assert!(platform::open_at(&parent, &name, Access::Read).is_err());
        assert!(platform::open_at(&parent, &name, Access::Write).is_err());
        std::fs::remove_file(&path).unwrap();
        let _socket = UnixListener::bind(&path).unwrap();
        assert!(platform::open_relative(&parent, &name, Access::Read).is_err());
        assert!(open_read(Path::new("/dev/null")).is_err());
    }

    #[test]
    fn rename_workspace_file_no_replace_refuses_existing_target_and_moves_absent() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let src = root.join("src.java");
        let existing = root.join("existing.java");
        let moved = root.join("moved.java");
        std::fs::write(&src, b"source").unwrap();
        std::fs::write(&existing, b"keep").unwrap();

        let scope = Scope::new(root.clone(), vec![]).unwrap();
        let (from_parent, from_name) = scope.parent(&src, true).unwrap();
        let (to_parent, to_name) = scope.parent(&existing, true).unwrap();
        let err = platform::rename_file_no_replace(&from_parent, &from_name, &to_parent, &to_name)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&src).unwrap(), b"source");
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");

        let (moved_parent, moved_name) = scope.parent(&moved, true).unwrap();
        platform::rename_file_no_replace(&from_parent, &from_name, &moved_parent, &moved_name)
            .unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"source");

        let err = rename_workspace_file_no_replace(&moved, &existing).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
        let moved_again = root.join("moved_again.java");
        rename_workspace_file_no_replace(&moved, &moved_again).unwrap();
        assert!(!moved.exists());
        assert_eq!(std::fs::read(&moved_again).unwrap(), b"source");
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn exclusive_rename_refuses_a_late_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let parent = platform::open_root(&root).unwrap();
        let source = root.join("source");
        let target = root.join("target");
        std::fs::write(&source, b"source").unwrap();

        assert!(!target.exists());
        std::fs::write(&target, b"late destination").unwrap();
        let error = platform::rename_exclusive(&parent, "source", &parent, "target").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        assert_eq!(std::fs::read(&target).unwrap(), b"late destination");

        let error = platform::rename_exclusive(rustix::fs::CWD, &source, rustix::fs::CWD, &target)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
        assert_eq!(std::fs::read(&target).unwrap(), b"late destination");

        std::fs::remove_file(&target).unwrap();
        platform::rename_exclusive(&parent, "source", &parent, "target").unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"source");
        platform::rename_exclusive(rustix::fs::CWD, &target, rustix::fs::CWD, &source).unwrap();
        assert!(!target.exists());
        assert_eq!(std::fs::read(&source).unwrap(), b"source");
    }
}
