// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory substitutes for the agent setup storage and detection ports.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use vlie_agent_setup::agents::AgentPathProbe;
use vlie_agent_setup::agents::TargetOs;
use vlie_agent_setup::skills::LockMode;
use vlie_agent_setup::skills::ReplaceOutcome;
use vlie_agent_setup::skills::SkillStore;
use vlie_agent_setup::skills::SkillsError;
use vlie_agent_setup::skills::sha256_hex;
use vlie_agent_setup::skills::validate_relative_path;

/// In-memory skill storage with the same digest, path and no-clobber semantics
/// as the disk adapter. Backing state is observable independently of reports.
#[derive(Default)]
pub struct MemoryStore {
    root: PathBuf,
    root_exists: Cell<bool>,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    directories: RefCell<BTreeSet<String>>,
    manifest: RefCell<Option<Vec<u8>>>,
    fail_create: Cell<Option<&'static str>>,
    replacement_after_read: RefCell<Option<(String, Vec<u8>)>>,
    fail_read_after_replace: Cell<Option<&'static str>>,
    fail_read: Cell<Option<&'static str>>,
}

impl MemoryStore {
    /// Seeds a file independently of the storage API.
    pub fn set_file(&self, path: &str, bytes: &[u8]) {
        self.root_exists.set(true);
        if let Some((parent, _)) = path.rsplit_once('/') {
            self.set_directory(parent);
        }
        self.files
            .borrow_mut()
            .insert(path.to_owned(), bytes.to_vec());
    }

    /// Seeds the raw manifest independently of the storage API.
    pub fn set_manifest(&self, bytes: &[u8]) {
        self.root_exists.set(true);
        *self.manifest.borrow_mut() = Some(bytes.to_vec());
    }

    /// Whether a mutating operation has created the root directory.
    pub fn root_exists(&self) -> bool {
        self.root_exists.get()
    }

    /// Seeds an empty directory and its real parents independently of the storage API.
    pub fn set_directory(&self, path: &str) {
        self.root_exists.set(true);
        let mut directories = self.directories.borrow_mut();
        directories.insert(path.to_owned());
        let mut parent = path;
        while let Some((prefix, _)) = parent.rsplit_once('/') {
            directories.insert(prefix.to_owned());
            parent = prefix;
        }
    }

    /// Whether the specified relative parent directory exists.
    pub fn directory_exists(&self, path: &str) -> bool {
        self.directories.borrow().contains(path)
    }

    /// Causes the next creation of this file to return an I/O error.
    pub fn fail_create(&self, path: &'static str) {
        self.fail_create.set(Some(path));
    }

    /// Simulates an independent writer changing the file immediately after a read.
    pub fn replace_after_read(&self, path: &str, bytes: &[u8]) {
        *self.replacement_after_read.borrow_mut() = Some((path.to_owned(), bytes.to_vec()));
    }

    /// Causes the first read of a path following its successful replacement to fail.
    pub fn fail_read_after_replace(&self, path: &'static str) {
        self.fail_read_after_replace.set(Some(path));
    }

    fn native_path(&self, path: &str) -> PathBuf {
        let mut native = self.root.clone();
        native.extend(path.split('/'));
        native
    }

    fn conflict(&self, path: &str) -> SkillsError {
        SkillsError::Conflict {
            path: self.native_path(path),
        }
    }

    fn io_error(&self, path: &str) -> SkillsError {
        SkillsError::Io {
            path: self.native_path(path),
            source: io::Error::other("disk error"),
        }
    }

    fn inspect(&self, path: &str) -> Result<(), SkillsError> {
        self.inspect_parents(path)?;
        if self.directory_exists(path) {
            return Err(SkillsError::NotRegularFile {
                path: self.native_path(path),
            });
        }
        Ok(())
    }

    fn inspect_parents(&self, path: &str) -> Result<(), SkillsError> {
        validate_relative_path(path)?;
        let files = self.files.borrow();
        let mut parent = path;
        while let Some((prefix, _)) = parent.rsplit_once('/') {
            if files.contains_key(prefix) {
                return Err(SkillsError::NotRegularFile {
                    path: self.native_path(prefix),
                });
            }
            parent = prefix;
        }
        Ok(())
    }

    fn prune_parents(&self, path: &str) {
        let files = self.files.borrow();
        let mut directories = self.directories.borrow_mut();
        let mut parent = path;
        while let Some((prefix, _)) = parent.rsplit_once('/') {
            let below = format!("{prefix}/");
            if !directories.contains(prefix)
                || files.keys().any(|key| key.starts_with(&below))
                || directories.iter().any(|key| key.starts_with(&below))
            {
                break;
            }
            directories.remove(prefix);
            parent = prefix;
        }
    }
}

impl SkillStore for MemoryStore {
    fn root(&self) -> &Path {
        &self.root
    }

    fn with_lock<T>(
        &self,
        mode: LockMode,
        operation: impl FnOnce() -> Result<T, SkillsError>,
    ) -> Result<T, SkillsError> {
        if mode == LockMode::CreateDirectory {
            self.root_exists.set(true);
        }
        operation()
    }

    fn manifest(&self) -> Result<Option<Vec<u8>>, SkillsError> {
        Ok(self.manifest.borrow().clone())
    }

    fn exists(&self, path: &str) -> Result<bool, SkillsError> {
        self.inspect(path)?;
        Ok(self.files.borrow().contains_key(path))
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, SkillsError> {
        self.inspect(path)?;
        if self.fail_read.get() == Some(path) {
            self.fail_read.set(None);
            return Err(self.io_error(path));
        }
        let content = self.files.borrow().get(path).cloned();
        let mut replacement = self.replacement_after_read.borrow_mut();
        if replacement
            .as_ref()
            .is_some_and(|(target, _)| target == path)
            && let Some((_, bytes)) = replacement.take()
        {
            self.set_file(path, &bytes);
        }
        Ok(content)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<(), SkillsError> {
        if self.exists(path)? {
            return Err(self.conflict(path));
        }
        if self.fail_create.get() == Some(path) {
            self.fail_create.set(None);
            return Err(self.io_error(path));
        }
        self.set_file(path, bytes);
        Ok(())
    }

    fn replace(
        &self,
        path: &str,
        expected: Option<&str>,
        bytes: &[u8],
    ) -> Result<ReplaceOutcome, SkillsError> {
        self.inspect(path)?;
        let current = self
            .files
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| self.conflict(path))?;
        let outcome = ReplaceOutcome::classify(&current, expected, bytes);
        if outcome == ReplaceOutcome::Replaced {
            self.set_file(path, bytes);
            if self.fail_read_after_replace.get() == Some(path) {
                self.fail_read.set(self.fail_read_after_replace.take());
            }
        }
        Ok(outcome)
    }

    fn remove(&self, path: &str, expected: Option<&str>) -> Result<bool, SkillsError> {
        self.inspect(path)?;
        let current = self.files.borrow().get(path).cloned();
        let removed = if let Some(current) = current {
            if expected.is_some_and(|expected| sha256_hex(&current) != expected) {
                return Err(self.conflict(path));
            }
            self.files.borrow_mut().remove(path);
            true
        } else {
            false
        };
        self.prune_parents(path);
        Ok(removed)
    }

    fn prune_empty_parents(&self, path: &str) -> Result<(), SkillsError> {
        self.inspect_parents(path)?;
        self.prune_parents(path);
        Ok(())
    }

    fn write_manifest(&self, bytes: &[u8]) -> Result<(), SkillsError> {
        self.set_manifest(bytes);
        Ok(())
    }

    fn remove_manifest(&self) -> Result<bool, SkillsError> {
        Ok(self.manifest.borrow_mut().take().is_some())
    }
}

/// The filesystem states that matter to an agent detection probe.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum EntryKind {
    /// A directory, including a symlink resolving to a directory.
    Directory,
    /// A non-executable regular file or symlink resolving to one.
    File,
    /// An executable regular file or symlink resolving to one.
    Executable,
    /// A symbolic link with no existing target.
    DanglingSymlink,
}

/// In-memory observations of paths made by agent detection.
#[derive(Default)]
pub struct MemoryProbe(BTreeMap<PathBuf, EntryKind>);

impl MemoryProbe {
    /// Records a path and what it resolves to.
    pub fn insert(&mut self, path: PathBuf, kind: EntryKind) {
        self.0.insert(path, kind);
    }
}

impl AgentPathProbe for MemoryProbe {
    fn exists(&self, path: &Path) -> bool {
        self.0
            .get(path)
            .is_some_and(|kind| *kind != EntryKind::DanglingSymlink)
    }

    fn is_file(&self, path: &Path) -> bool {
        matches!(
            self.0.get(path),
            Some(EntryKind::File | EntryKind::Executable)
        )
    }

    fn is_executable(&self, path: &Path, os: TargetOs) -> bool {
        if os == TargetOs::Windows {
            self.is_file(path)
        } else {
            self.0.get(path) == Some(&EntryKind::Executable)
        }
    }
}
