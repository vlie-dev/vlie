// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory filesystem substitute for development-tool workflows.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem, copy_directory};

#[derive(Clone)]
enum Contents {
    File(Vec<u8>),
    Directory,
    Link(PathBuf),
    Other,
}

#[derive(Clone)]
struct Entry {
    contents: Contents,
    readonly: bool,
    executable: bool,
    modified: SystemTime,
    accessed: SystemTime,
}

impl Entry {
    fn new(contents: Contents) -> Self {
        Self {
            contents,
            readonly: false,
            executable: false,
            modified: UNIX_EPOCH,
            accessed: UNIX_EPOCH,
        }
    }

    fn kind(&self) -> EntryKind {
        match self.contents {
            Contents::File(_) => EntryKind::File,
            Contents::Directory => EntryKind::Directory,
            Contents::Link(_) => EntryKind::Symlink,
            Contents::Other => EntryKind::Other,
        }
    }
}

/// The operation on which the substitute can return a prescribed error.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileOperation {
    /// Reading contents.
    Read,
    /// Listing a directory.
    Children,
    /// Reading entry kind or metadata.
    Metadata,
    /// Resolving an alias or link.
    Canonicalize,
    /// Creating directories.
    Create,
    /// Writing or appending content.
    Write,
    /// Copying a file or directory; keyed by destination.
    Copy,
    /// Removing an entry.
    Remove,
    /// Moving an entry; keyed by destination.
    Rename,
    /// Changing access permissions.
    Permissions,
}

/// An independent filesystem containing file bytes, metadata and named links.
/// Fixture insertion creates parent directories and bypasses permission checks.
#[derive(Default)]
pub struct MemoryFileSystem {
    entries: BTreeMap<PathBuf, Entry>,
    failures: BTreeMap<(FileOperation, PathBuf), io::ErrorKind>,
    one_shot_failures: Mutex<BTreeMap<(FileOperation, PathBuf), io::ErrorKind>>,
}

impl MemoryFileSystem {
    /// Adds a directory and any absent parents to a fixture.
    pub fn put_directory(&mut self, path: impl AsRef<Path>) {
        let path = normalize(path.as_ref());
        for ancestor in path.ancestors() {
            self.entries
                .entry(ancestor.to_owned())
                .or_insert_with(|| Entry::new(Contents::Directory));
        }
    }

    /// Adds or replaces a regular file in a fixture.
    pub fn put_file(&mut self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) {
        self.put(path.as_ref(), Contents::File(contents.as_ref().to_vec()));
    }

    /// Adds a symbolic link; a relative target is resolved from its parent.
    pub fn put_symlink(&mut self, path: impl AsRef<Path>, target: impl Into<PathBuf>) {
        self.put(path.as_ref(), Contents::Link(target.into()));
    }

    /// Adds an entry other than a regular file, directory or symbolic link.
    pub fn put_other(&mut self, path: impl AsRef<Path>) {
        self.put(path.as_ref(), Contents::Other);
    }

    /// Sets a fixture entry's modification time.
    pub fn set_modified(&mut self, path: &Path, time: SystemTime) -> io::Result<()> {
        self.entry_mut(path)?.modified = time;
        Ok(())
    }

    /// Sets a fixture entry's last access time.
    pub fn set_accessed(&mut self, path: &Path, time: SystemTime) -> io::Result<()> {
        self.entry_mut(path)?.accessed = time;
        Ok(())
    }

    /// Prescribes an I/O failure for a particular operation and path.
    pub fn set_failure(
        &mut self,
        operation: FileOperation,
        path: impl AsRef<Path>,
        kind: io::ErrorKind,
    ) {
        self.failures
            .insert((operation, normalize(path.as_ref())), kind);
    }

    /// Prescribes an I/O failure for the next matching operation only. A later
    /// retry or recovery observes the ordinary filesystem behavior.
    pub fn fail_once(
        &mut self,
        operation: FileOperation,
        path: impl AsRef<Path>,
        kind: io::ErrorKind,
    ) {
        self.one_shot_failures
            .get_mut()
            .insert((operation, normalize(path.as_ref())), kind);
    }

    /// Reads the stored permission flag without following links.
    pub fn readonly(&self, path: &Path) -> bool {
        self.entry(path).is_ok_and(|entry| entry.readonly)
    }

    fn put(&mut self, path: &Path, contents: Contents) {
        let path = normalize(path);
        if let Some(parent) = path.parent() {
            self.put_directory(parent);
        }
        self.entries.insert(path, Entry::new(contents));
    }

    fn check(&self, operation: FileOperation, path: &Path) -> io::Result<()> {
        let key = (operation, normalize(path));
        if let Some(kind) = self.one_shot_failures.lock().remove(&key) {
            return Err(kind.into());
        }
        if let Some(kind) = self.failures.get(&key) {
            return Err((*kind).into());
        }
        Ok(())
    }

    fn entry(&self, path: &Path) -> io::Result<&Entry> {
        self.entries
            .get(&normalize(path))
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn entry_mut(&mut self, path: &Path) -> io::Result<&mut Entry> {
        self.entries
            .get_mut(&normalize(path))
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn resolve(&self, path: &Path, follow_final: bool) -> io::Result<PathBuf> {
        let mut path = path.to_path_buf();
        let mut visited = BTreeSet::new();
        // Resolve links before processing a subsequent parent component,
        // just as traversing a native directory does.
        for _ in 0..40 {
            if !visited.insert(path.clone()) {
                return Err(io::Error::other("symbolic link cycle"));
            }
            let mut resolved = PathBuf::new();
            let mut redirected = None;
            let mut components = path.components().peekable();
            while let Some(component) = components.next() {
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
                    _ => resolved.push(component.as_os_str()),
                }
                if components.peek().is_none() && !follow_final {
                    continue;
                }
                if let Ok(entry) = self.entry(&resolved) {
                    match &entry.contents {
                        Contents::Link(target) => {
                            let parent = resolved.parent().unwrap_or_else(|| Path::new(""));
                            let mut next = parent.join(target);
                            for remaining in components.by_ref() {
                                next.push(remaining.as_os_str());
                            }
                            redirected = Some(next);
                            break;
                        }
                        Contents::Directory => {}
                        _ if components.peek().is_some() => {
                            return Err(io::ErrorKind::NotADirectory.into());
                        }
                        _ => {}
                    }
                }
            }
            if let Some(next) = redirected {
                path = next;
            } else {
                return Ok(resolved);
            }
        }
        Err(io::Error::other("too many symbolic links"))
    }

    fn writable_parent(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or(io::ErrorKind::NotFound)?;
        let entry = self.entry(parent)?;
        if entry.kind() != EntryKind::Directory {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        if entry.readonly {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(result.components().next_back(), Some(Component::Normal(_))) {
                    result.pop();
                } else if !result.has_root() {
                    result.push("..");
                }
            }
            _ => result.push(component.as_os_str()),
        }
    }
    result
}

impl ReadFileSystem for MemoryFileSystem {
    fn read_text(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.read_bytes(path)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn children(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        self.check(FileOperation::Children, path)?;
        let resolved = self.resolve(path, true)?;
        if self.entry(&resolved)?.kind() != EntryKind::Directory {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(self
            .entries
            .keys()
            .filter(|entry| entry.parent() == Some(&resolved))
            .filter_map(|entry| entry.file_name().map(|name| path.join(name)))
            .collect())
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.resolve(path, true)
            .and_then(|resolved| self.entry(&resolved))
            .is_ok_and(|entry| entry.kind() == EntryKind::Directory)
    }

    fn file_len(&self, path: &Path) -> Option<u64> {
        let resolved = self.resolve(path, true).ok()?;
        match &self.entry(&resolved).ok()?.contents {
            Contents::File(contents) => u64::try_from(contents.len()).ok(),
            _ => None,
        }
    }
}

impl FileSystem for MemoryFileSystem {
    fn entry_kind(&self, path: &Path) -> io::Result<EntryKind> {
        self.check(FileOperation::Metadata, path)?;
        Ok(self.entry(&self.resolve(path, false)?)?.kind())
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.check(FileOperation::Canonicalize, path)?;
        let resolved = self.resolve(path, true)?;
        self.entry(&resolved)?;
        Ok(resolved)
    }

    fn modified(&self, path: &Path) -> io::Result<SystemTime> {
        self.check(FileOperation::Metadata, path)?;
        Ok(self.entry(&self.resolve(path, false)?)?.modified)
    }

    fn accessed(&self, path: &Path) -> io::Result<SystemTime> {
        self.check(FileOperation::Metadata, path)?;
        Ok(self.entry(&self.resolve(path, false)?)?.accessed)
    }

    fn read_bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.check(FileOperation::Read, path)?;
        match &self.entry(&self.resolve(path, true)?)?.contents {
            Contents::File(contents) => Ok(contents.clone()),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    fn create_dir(&mut self, path: &Path) -> io::Result<()> {
        self.check(FileOperation::Create, path)?;
        let path = self.resolve(path, false)?;
        if self.entries.contains_key(&path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.writable_parent(&path)?;
        self.entries.insert(path, Entry::new(Contents::Directory));
        Ok(())
    }

    fn create_dir_all(&mut self, path: &Path) -> io::Result<()> {
        self.check(FileOperation::Create, path)?;
        let path = self.resolve(path, true)?;
        let mut missing = Vec::new();
        for ancestor in path.ancestors() {
            if let Ok(entry) = self.entry(ancestor) {
                if entry.kind() != EntryKind::Directory {
                    return Err(io::ErrorKind::NotADirectory.into());
                }
                if !missing.is_empty() && entry.readonly {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                break;
            }
            missing.push(ancestor.to_owned());
        }
        for directory in missing.into_iter().rev() {
            self.entries
                .insert(directory, Entry::new(Contents::Directory));
        }
        Ok(())
    }

    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.check(FileOperation::Write, path)?;
        let path = self.resolve(path, true)?;
        if let Ok(entry) = self.entry_mut(&path) {
            if entry.readonly {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if let Contents::File(contents) = &mut entry.contents {
                *contents = bytes.to_vec();
                return Ok(());
            }
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.writable_parent(&path)?;
        self.entries
            .insert(path, Entry::new(Contents::File(bytes.to_vec())));
        Ok(())
    }

    fn append(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut contents = match self.read_bytes(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        contents.extend_from_slice(bytes);
        self.write(path, &contents)
    }

    fn copy_file(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        self.check(FileOperation::Copy, destination)?;
        let source = self.resolve(source, true)?;
        let original = self.entry(&source)?.clone();
        let Contents::File(bytes) = &original.contents else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        self.write(destination, bytes)?;
        let destination = self.resolve(destination, true)?;
        self.entries.insert(destination, original);
        Ok(())
    }

    fn copy_tree(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        self.check(FileOperation::Copy, destination)?;
        copy_directory(self, source, destination)
    }

    fn remove_tree(&mut self, path: &Path) -> io::Result<()> {
        self.check(FileOperation::Remove, path)?;
        let path = self.resolve(path, false)?;
        self.writable_parent(&path)?;
        let kind = self.entry(&path)?.kind();
        if kind != EntryKind::Directory && kind != EntryKind::Symlink {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        self.entries.retain(|entry, _| !entry.starts_with(&path));
        Ok(())
    }

    fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        self.check(FileOperation::Remove, path)?;
        let path = self.resolve(path, false)?;
        self.writable_parent(&path)?;
        if self.entry(&path)?.kind() == EntryKind::Directory {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        self.entries.remove(&path);
        Ok(())
    }

    fn rename(&mut self, source: &Path, destination: &Path) -> io::Result<()> {
        self.check(FileOperation::Rename, destination)?;
        let source = self.resolve(source, false)?;
        let destination = self.resolve(destination, false)?;
        if source == destination {
            self.entry(&source)?;
            return Ok(());
        }
        if destination.starts_with(&source) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.writable_parent(&source)?;
        self.writable_parent(&destination)?;
        let source_entry = self.entry(&source)?;
        let source_kind = source_entry.kind();
        // Linux requires write access to a directory when changing its parent
        // because the rename changes the directory's `..` entry. Model this
        // nonprivileged behavior on every host so store tests catch it.
        if source_kind == EntryKind::Directory
            && source_entry.readonly
            && source.parent() != destination.parent()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Ok(existing) = self.entry(&destination) {
            match (
                source_kind == EntryKind::Directory,
                existing.kind() == EntryKind::Directory,
            ) {
                (true, false) => return Err(io::ErrorKind::NotADirectory.into()),
                (false, true) => return Err(io::ErrorKind::IsADirectory.into()),
                (true, true) if !self.children(&destination)?.is_empty() => {
                    return Err(io::ErrorKind::DirectoryNotEmpty.into());
                }
                _ => {}
            }
            self.entries.remove(&destination);
        }
        let keys: Vec<PathBuf> = self
            .entries
            .keys()
            .filter(|path| path.starts_with(&source))
            .cloned()
            .collect();
        for key in keys {
            let entry = self.entries.remove(&key).ok_or(io::ErrorKind::NotFound)?;
            let relative = key.strip_prefix(&source).map_err(io::Error::other)?;
            self.entries.insert(destination.join(relative), entry);
        }
        Ok(())
    }

    fn set_readonly(&mut self, path: &Path, readonly: bool) -> io::Result<()> {
        self.check(FileOperation::Permissions, path)?;
        let resolved = self.resolve(path, true)?;
        self.entry_mut(&resolved)?.readonly = readonly;
        Ok(())
    }

    fn set_executable(&mut self, path: &Path) -> io::Result<()> {
        self.check(FileOperation::Permissions, path)?;
        let resolved = self.resolve(path, true)?;
        let entry = self.entry_mut(&resolved)?;
        if entry.kind() != EntryKind::File {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // The native executable mode is 0755, which also restores owner write permission.
        entry.executable = true;
        entry.readonly = false;
        Ok(())
    }

    fn executable(&self, path: &Path) -> bool {
        self.resolve(path, true)
            .and_then(|resolved| self.entry(&resolved))
            .is_ok_and(|entry| entry.kind() == EntryKind::File && entry.executable)
    }
}
