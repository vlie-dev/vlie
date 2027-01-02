// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Confined storage operations used by skill installation and reconciliation.

use std::path::Path;

use crate::atomic_output::AtomicFileOps;
use crate::atomic_output::NativeFileOps;

use super::SkillsError;
use super::fs;
use super::manifest::MANIFEST_FILE_NAME;
use super::manifest::manifest_path;
use super::manifest::sha256_hex;

/// The result of attempting to replace a tracked skill file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReplaceOutcome {
    /// Existing bytes match the payload, so no change is necessary.
    AlreadyMatches,
    /// Existing bytes differ from the expected digest; keep the local copy.
    ModifiedLocally,
    /// Replace the existing file.
    Replaced,
}

impl ReplaceOutcome {
    /// Determines whether the current bytes should be replaced. A missing
    /// expected digest permits replacement regardless of the current content.
    #[must_use]
    pub fn classify(current: &[u8], expected_sha256: Option<&str>, payload: &[u8]) -> Self {
        if current == payload {
            Self::AlreadyMatches
        } else if expected_sha256.is_some_and(|expected| sha256_hex(current) != expected) {
            Self::ModifiedLocally
        } else {
            Self::Replaced
        }
    }
}

/// How a directory lock handles an absent root.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// Create the root directory if it is absent.
    CreateDirectory,
    /// Run the operation without creating an absent root.
    ExistingDirectory,
}

/// Storage contract for one skills directory. File paths passed to this port
/// are validated relative POSIX skill paths. Implementations must reject
/// symlinks and special files inside the directory, serialize cooperating
/// updates under one stable lock, and commit file edits atomically.
pub trait SkillStore {
    /// Directory used to label previews and error messages.
    fn root(&self) -> &Path;

    /// Runs an operation under the directory's stable exclusive lock.
    ///
    /// # Errors
    /// Returns lock, directory creation, or operation errors.
    fn with_lock<T>(
        &self,
        mode: LockMode,
        operation: impl FnOnce() -> Result<T, SkillsError>,
    ) -> Result<T, SkillsError>;

    /// Reads the raw manifest bytes, or returns `None` when absent.
    ///
    /// # Errors
    /// Returns confinement and read errors.
    fn manifest(&self) -> Result<Option<Vec<u8>>, SkillsError>;

    /// Checks whether one confined regular skill file exists.
    ///
    /// # Errors
    /// Returns confinement and metadata errors.
    fn exists(&self, path: &str) -> Result<bool, SkillsError>;

    /// Reads a confined regular skill file, or returns `None` when absent.
    ///
    /// # Errors
    /// Returns confinement and read errors.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, SkillsError>;

    /// Creates a new confined file without clobbering a competing writer.
    ///
    /// # Errors
    /// Returns confinement, filesystem, or conflict errors.
    fn create(&self, path: &str, bytes: &[u8]) -> Result<(), SkillsError>;

    /// Classifies and atomically replaces a confined file under its file lock.
    ///
    /// # Errors
    /// Returns confinement, filesystem, or conflict errors.
    fn replace(
        &self,
        path: &str,
        expected: Option<&str>,
        bytes: &[u8],
    ) -> Result<ReplaceOutcome, SkillsError>;

    /// Deletes a confined file if its digest matches and prunes empty parents.
    /// An absent target returns `false`; an absent digest permits deletion.
    ///
    /// # Errors
    /// Returns confinement, filesystem, or conflict errors.
    fn remove(&self, path: &str, expected: Option<&str>) -> Result<bool, SkillsError>;

    /// Prunes empty real parent directories of a validated skill path without
    /// removing its file. The root directory always remains.
    ///
    /// # Errors
    /// Returns path validation or confinement errors.
    fn prune_empty_parents(&self, path: &str) -> Result<(), SkillsError>;

    /// Atomically checkpoints the raw manifest bytes.
    ///
    /// # Errors
    /// Returns confinement and write errors.
    fn write_manifest(&self, bytes: &[u8]) -> Result<(), SkillsError>;

    /// Removes the manifest, returning `false` if absent.
    ///
    /// # Errors
    /// Returns confinement and removal errors.
    fn remove_manifest(&self) -> Result<bool, SkillsError>;
}

/// Confined on-disk implementation of the skill storage contract.
pub struct DirectoryStore<'a> {
    root: &'a Path,
    operations: &'a dyn AtomicFileOps,
}

impl<'a> DirectoryStore<'a> {
    /// Uses `root` as the skills directory.
    #[must_use]
    pub fn new(root: &'a Path) -> Self {
        Self::with_operations(root, &NativeFileOps)
    }

    /// Uses the supplied atomic publication adapter for this directory.
    #[must_use]
    pub fn with_operations(root: &'a Path, operations: &'a dyn AtomicFileOps) -> Self {
        Self { root, operations }
    }
}

impl SkillStore for DirectoryStore<'_> {
    fn root(&self) -> &Path {
        self.root
    }

    fn with_lock<T>(
        &self,
        mode: LockMode,
        operation: impl FnOnce() -> Result<T, SkillsError>,
    ) -> Result<T, SkillsError> {
        fs::with_dir_lock(self.root, mode, operation)
    }

    fn manifest(&self) -> Result<Option<Vec<u8>>, SkillsError> {
        fs::read_confined_regular_file_if_exists(self.root, &manifest_path(self.root))
    }

    fn exists(&self, path: &str) -> Result<bool, SkillsError> {
        super::manifest::validate_relative_path(path)?;
        fs::inspect_confined_target(self.root, path).map(|(_, exists)| exists)
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, SkillsError> {
        super::manifest::validate_relative_path(path)?;
        let target = fs::resolve_confined_path(self.root, path)?;
        fs::read_confined_regular_file_if_exists(self.root, &target)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<(), SkillsError> {
        super::manifest::validate_relative_path(path)?;
        fs::create_confined_file(self.root, self.operations, path, bytes)
    }

    fn replace(
        &self,
        path: &str,
        expected: Option<&str>,
        bytes: &[u8],
    ) -> Result<ReplaceOutcome, SkillsError> {
        super::manifest::validate_relative_path(path)?;
        fs::replace_confined_file(self.root, self.operations, path, expected, bytes)
    }

    fn remove(&self, path: &str, expected: Option<&str>) -> Result<bool, SkillsError> {
        super::manifest::validate_relative_path(path)?;
        fs::remove_confined_file(self.root, self.operations, path, expected)
    }

    fn prune_empty_parents(&self, path: &str) -> Result<(), SkillsError> {
        super::manifest::validate_relative_path(path)?;
        let target = fs::resolve_confined_path(self.root, path)?;
        fs::prune_empty_parents(self.root, target.parent());
        Ok(())
    }

    fn write_manifest(&self, bytes: &[u8]) -> Result<(), SkillsError> {
        fs::atomic_write_manifest_file(self.root, self.operations, &manifest_path(self.root), bytes)
    }

    fn remove_manifest(&self) -> Result<bool, SkillsError> {
        fs::remove_confined_file(self.root, self.operations, MANIFEST_FILE_NAME, None)
    }
}
