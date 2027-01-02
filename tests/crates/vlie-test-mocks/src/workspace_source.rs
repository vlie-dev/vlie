// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted workspace and build-discovery observations.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

use vlie_core::path::CanonicalPathSource;
use vlie_project_model::discovery::{PathIdentitySource, WorkspaceSource};
use vlie_project_model::repo_group::RepositorySource;
use vlie_sync_inputs::hashes::BuildDiscoverySource;
use vlie_sync_inputs::input_hash::{BuildInput, digest};

#[derive(Clone)]
enum Entry {
    Directory,
    File(Vec<u8>),
    Unreadable,
    Special,
    Link(PathBuf),
}

/// A read-only filesystem model with explicit workspace scope, typed entries,
/// aliases and unreadable files. All observations are independent of disk.
pub struct MemoryWorkspaceSource {
    roots: Vec<PathBuf>,
    cwd: PathBuf,
    devices: BTreeMap<PathBuf, u64>,
    entries: BTreeMap<PathBuf, Entry>,
    user_config: Option<PathBuf>,
    case_aliases: BTreeMap<PathBuf, PathBuf>,
}

fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}

impl MemoryWorkspaceSource {
    /// Allow workspace observations below `root`, including missing paths.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let mut source = Self {
            roots: vec![root.clone()],
            cwd: root.clone(),
            devices: BTreeMap::new(),
            entries: BTreeMap::new(),
            user_config: None,
            case_aliases: BTreeMap::new(),
        };
        source.directory(root);
        source
    }

    /// Assign a device to an existing subtree.
    pub fn device_at(&mut self, root: impl Into<PathBuf>, device: u64) {
        self.devices.insert(root.into(), device);
    }

    /// Permit observations below an additional root.
    pub fn allow(&mut self, root: impl Into<PathBuf>) {
        self.roots.push(root.into());
    }

    /// Set the user configuration location returned by discovery.
    pub fn user_config(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.allow(path.clone());
        self.user_config = Some(path);
    }

    /// Add a directory and any missing ancestor directories.
    pub fn directory(&mut self, path: impl Into<PathBuf>) {
        let path = lexical(&path.into());
        for ancestor in path.ancestors() {
            self.entries
                .entry(ancestor.to_path_buf())
                .or_insert(Entry::Directory);
        }
    }

    fn insert(&mut self, path: &Path, entry: Entry) {
        let path = lexical(path);
        if let Some(parent) = path.parent() {
            self.directory(parent);
        }
        self.entries.insert(path, entry);
    }

    /// Add a regular file with exact contents.
    pub fn file(&mut self, path: impl Into<PathBuf>, bytes: impl AsRef<[u8]>) {
        self.insert(&path.into(), Entry::File(bytes.as_ref().to_vec()));
    }

    /// Add a regular file that cannot be read.
    pub fn unreadable(&mut self, path: impl Into<PathBuf>) {
        self.insert(&path.into(), Entry::Unreadable);
    }

    /// Add a nonregular entry.
    pub fn special(&mut self, path: impl Into<PathBuf>) {
        self.insert(&path.into(), Entry::Special);
    }

    /// Add a link to an absolute target, including an absent or cyclic target.
    pub fn link(&mut self, path: impl Into<PathBuf>, target: impl Into<PathBuf>) {
        self.insert(&path.into(), Entry::Link(target.into()));
    }

    /// Script a spelling accepted by a case-insensitive filesystem without
    /// inserting a second directory entry.
    pub fn case_alias(&mut self, spelling: impl Into<PathBuf>, actual: impl Into<PathBuf>) {
        self.case_aliases.insert(spelling.into(), actual.into());
    }

    /// Observe the final entry without following its symbolic link. Parent
    /// traversal follows aliases as it does for filesystem metadata.
    pub fn entry_no_follow(&self, path: &Path) -> io::Result<()> {
        self.entry_without_follow(path).map(|_| ())
    }

    fn entry_without_follow(&self, path: &Path) -> io::Result<&Entry> {
        let Some(name) = path.file_name() else {
            return self.entry(path);
        };
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let directory = self.canonical(parent)?;
        if !self.raw_directory(&directory) {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let path = directory.join(name);
        let path = self.case_aliases.get(&path).unwrap_or(&path);
        self.entries
            .get(path)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
        self.follow(&self.cwd.join(path), 40)
    }

    fn follow(&self, path: &Path, remaining_links: usize) -> io::Result<PathBuf> {
        let mut current = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Prefix(_) | Component::RootDir => current.push(component.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    if !matches!(self.entries.get(&current), Some(Entry::Directory)) {
                        return Err(io::Error::from(io::ErrorKind::NotADirectory));
                    }
                    current.pop();
                }
                Component::Normal(name) => {
                    if !matches!(self.entries.get(&current), Some(Entry::Directory)) {
                        return Err(io::Error::from(io::ErrorKind::NotADirectory));
                    }
                    current.push(name);
                    if let Some(actual) = self.case_aliases.get(&current) {
                        current = actual.clone();
                    }
                    match self.entries.get(&current) {
                        Some(Entry::Link(target)) => {
                            let depth = remaining_links
                                .checked_sub(1)
                                .ok_or_else(|| io::Error::other("scripted link cycle"))?;
                            let target = current.parent().unwrap_or(&current).join(target);
                            current = self.follow(&target, depth)?;
                        }
                        Some(_) => {}
                        None => return Err(io::Error::from(io::ErrorKind::NotFound)),
                    }
                }
            }
        }
        self.entries
            .contains_key(&current)
            .then_some(current)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    fn resolved_path(&self, path: &Path) -> PathBuf {
        vlie_project_model::trust::paths::resolved_path_from(self, path)
    }

    fn entry(&self, path: &Path) -> io::Result<&Entry> {
        self.canonical(path)
            .map(|canonical| &self.entries[&canonical])
    }

    fn raw_file(&self, path: &Path) -> bool {
        matches!(self.entry(path), Ok(Entry::File(_) | Entry::Unreadable))
    }

    pub(crate) fn is_directory_no_follow(&self, path: &Path) -> bool {
        matches!(self.entry_without_follow(path), Ok(Entry::Directory))
    }

    fn raw_directory(&self, path: &Path) -> bool {
        matches!(self.entry(path), Ok(Entry::Directory))
    }

    pub(crate) fn read_bytes(&self, path: &Path) -> io::Result<&[u8]> {
        match self.entry(path)? {
            Entry::File(bytes) => Ok(bytes),
            Entry::Unreadable => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
            _ => Err(io::Error::from(io::ErrorKind::InvalidInput)),
        }
    }

    fn children(&self, directory: &Path) -> Vec<PathBuf> {
        let Ok(canonical) = self.canonical(directory) else {
            return Vec::new();
        };
        self.entries
            .keys()
            .filter(|path| path.parent() == Some(canonical.as_path()))
            .filter_map(|path| path.file_name().map(|name| directory.join(name)))
            .collect()
    }
}

impl WorkspaceSource for MemoryWorkspaceSource {
    fn absolute_path(&self, path: &Path) -> io::Result<PathBuf> {
        PathIdentitySource::absolute(self, path)
    }

    fn contains(&self, path: &Path) -> bool {
        let resolved = self.resolved_path(path);
        self.roots.iter().any(|root| resolved.starts_with(root))
    }

    fn is_file(&self, path: &Path) -> bool {
        self.contains(path) && self.raw_file(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.contains(path) && self.raw_directory(path)
    }

    fn names(&self, path: &Path) -> io::Result<Vec<OsString>> {
        if !WorkspaceSource::is_directory(self, path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(self
            .children(path)
            .into_iter()
            .filter_map(|path| path.file_name().map(OsString::from))
            .collect())
    }

    fn read(&self, path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
        if !self.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let bytes = self.read_bytes(path)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(bytes.to_vec())
    }
}

impl BuildDiscoverySource for MemoryWorkspaceSource {
    fn workspace(&self) -> &dyn WorkspaceSource {
        self
    }

    fn user_config_path(&self) -> Option<PathBuf> {
        self.user_config.clone()
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.canonical(path)
    }

    fn resolved(&self, path: &Path) -> PathBuf {
        self.resolved_path(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.raw_file(path)
    }

    fn is_regular_file_no_follow(&self, path: &Path) -> bool {
        matches!(
            self.entry_without_follow(path),
            Ok(Entry::File(_) | Entry::Unreadable)
        )
    }

    fn entry_no_follow(&self, path: &Path) -> io::Result<()> {
        self.entry_no_follow(path)
    }

    fn has_file_under(&self, directory: &Path) -> bool {
        if !self.raw_directory(directory) {
            return false;
        }
        let found = std::cell::Cell::new(false);
        self.walk(directory, &|_| !found.get(), &mut |path| {
            if self.raw_file(path) {
                found.set(true);
            }
        });
        found.get()
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.raw_directory(path)
    }

    fn has_vcs_marker(&self, path: &Path) -> bool {
        vlie_project_model::trust::has_vcs_root_marker_from(self, path)
    }

    fn entries(&self, directory: &Path) -> Vec<PathBuf> {
        self.children(directory)
    }

    fn hash(&self, path: &Path) -> BuildInput {
        match self.entry(path) {
            Ok(Entry::File(bytes)) => {
                BuildInput::Regular(digest(bytes.as_slice()).expect("memory read"))
            }
            Ok(Entry::Directory | Entry::Special) => BuildInput::NotRegular,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                BuildInput::Missing
            }
            Ok(Entry::Unreadable | Entry::Link(_)) | Err(_) => BuildInput::Unreadable,
        }
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        self.read_bytes(path).ok().map(<[u8]>::to_vec)
    }

    fn walk(&self, root: &Path, enter: &dyn Fn(&Path) -> bool, visit: &mut dyn FnMut(&Path)) {
        match self.entry_without_follow(root) {
            Ok(Entry::Directory) => {}
            Ok(Entry::Link(_)) if self.raw_directory(root) => visit(root),
            // WalkDir follows the root link for metadata, and skips it when dangling.
            Ok(Entry::Link(_)) if self.entry(root).is_err() => return,
            Ok(_) => {
                visit(root);
                return;
            }
            Err(_) => return,
        }
        let mut pending = self.children(root);
        pending.reverse();
        while let Some(path) = pending.pop() {
            let is_link = matches!(self.entry_without_follow(&path), Ok(Entry::Link(_)));
            if !is_link && self.raw_directory(&path) {
                if enter(&path) {
                    pending.extend(self.children(&path).into_iter().rev());
                }
            } else {
                visit(&path);
            }
        }
    }
}

impl vlie_sync_core::tool::WrapperSource for MemoryWorkspaceSource {
    fn resolve_regular_file(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        if self.raw_file(path) {
            self.canonical(path).map(Some)
        } else {
            Ok(None)
        }
    }

    fn has_nested_vcs_root(&self, directory: &Path, root: &Path) -> bool {
        vlie_project_model::trust::has_nested_vcs_root_from(self, directory, root)
    }
}

impl CanonicalPathSource for MemoryWorkspaceSource {
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.canonical(path)
    }

    fn entry_exists(&self, path: &Path) -> io::Result<()> {
        self.entry_no_follow(path)
    }
}

impl PathIdentitySource for MemoryWorkspaceSource {
    fn current_dir(&self) -> io::Result<PathBuf> {
        Ok(self.cwd.clone())
    }

    fn is_symlink(&self, path: &Path) -> bool {
        matches!(self.entry_without_follow(path), Ok(Entry::Link(_)))
    }

    fn read_link(&self, path: &Path) -> io::Result<PathBuf> {
        match self.entry_without_follow(path)? {
            Entry::Link(target) => Ok(target.clone()),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.raw_directory(path)
    }

    fn device_id(&self, path: &Path) -> Option<u64> {
        let path = self.canonical(path).ok()?;
        Some(
            path.ancestors()
                .find_map(|ancestor| self.devices.get(ancestor).copied())
                .unwrap_or(1),
        )
    }
}

impl RepositorySource for MemoryWorkspaceSource {
    fn identity(&self) -> &dyn PathIdentitySource {
        self
    }

    fn entry_is_directory(&self, path: &Path) -> Option<bool> {
        if !self.contains(path) {
            return None;
        }
        match self.entry(path) {
            Ok(Entry::Directory) => Some(true),
            Ok(Entry::File(_) | Entry::Unreadable) => Some(false),
            _ => None,
        }
    }

    fn workspace_device(&self, path: &Path) -> Option<u64> {
        self.entry_is_directory(path)?;
        self.device_id(path)
    }
}
