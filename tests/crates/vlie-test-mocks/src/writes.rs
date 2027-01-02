// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted transaction filesystem adapter.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vlie_workspace_writes::write::{NativeTransactionStorage, TransactionStorage};

/// The physical storage operation to fail. Rename operations match their
/// destination path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    CreateNew,
    WriteFile,
    Rename,
    RenameNoReplace,
    RemoveFile,
    CreateDirectory,
    CreateDirectories,
    RemoveDirectory,
    RemoveDirectoryTree,
    FlushDirectory,
}

/// A one-shot I/O failure for a particular operation and path.
pub struct Fault {
    operation: Operation,
    path: PathBuf,
    descendants: bool,
    skip: usize,
}

impl Fault {
    /// Fail the first matching operation on an exact path.
    pub fn at(operation: Operation, path: impl Into<PathBuf>) -> Self {
        Self {
            operation,
            path: path.into(),
            descendants: false,
            skip: 0,
        }
    }

    /// Fail the first matching operation under a path (for generated names).
    pub fn under(operation: Operation, path: impl Into<PathBuf>) -> Self {
        Self {
            descendants: true,
            ..Self::at(operation, path)
        }
    }

    /// Allow `count` matching calls before failing the next one.
    pub fn after_matches(mut self, count: usize) -> Self {
        self.skip = count;
        self
    }

    fn matches(&self, operation: Operation, path: &Path) -> bool {
        if self.operation != operation {
            return false;
        }
        let same = |expected: &Path, observed: &Path| {
            if self.descendants {
                observed != expected && observed.starts_with(expected)
            } else {
                observed == expected
            }
        };
        same(&self.path, path) || same(&canonical(&self.path), &canonical(path))
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::path::absolute(path)
        .and_then(|path| vlie_core::canonical_target(&path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// A native transaction adapter with scripted I/O failures.
pub struct ScriptedFault {
    failures: Vec<Fault>,
}

impl ScriptedFault {
    /// Script the supplied one-shot failures in their matching order.
    pub fn new(failures: impl IntoIterator<Item = Fault>) -> Self {
        Self {
            failures: failures.into_iter().collect(),
        }
    }

    /// An adapter that delegates all operations to the native implementation.
    pub fn none() -> Self {
        Self::new([])
    }

    fn check(&mut self, operation: Operation, path: &Path) -> io::Result<()> {
        let Some(index) = self
            .failures
            .iter()
            .position(|fault| fault.matches(operation, path))
        else {
            return Ok(());
        };
        if self.failures[index].skip != 0 {
            self.failures[index].skip -= 1;
            return Ok(());
        }
        self.failures.remove(index);
        Err(io::Error::other(format!(
            "injected {operation:?} failure for {}",
            path.display()
        )))
    }
}

impl TransactionStorage for ScriptedFault {
    fn create_new(&mut self, path: &Path) -> io::Result<fs::File> {
        self.check(Operation::CreateNew, path)?;
        NativeTransactionStorage.create_new(path)
    }

    fn write_file(
        &mut self,
        path: &Path,
        file: &mut fs::File,
        bytes: &[u8],
        perms: Option<&fs::Permissions>,
    ) -> io::Result<()> {
        self.check(Operation::WriteFile, path)?;
        NativeTransactionStorage.write_file(path, file, bytes, perms)
    }

    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.check(Operation::Rename, to)?;
        NativeTransactionStorage.rename(from, to)
    }

    fn rename_no_replace(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.check(Operation::RenameNoReplace, to)?;
        NativeTransactionStorage.rename_no_replace(from, to)
    }

    fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::RemoveFile, path)?;
        NativeTransactionStorage.remove_file(path)
    }

    fn create_directory(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::CreateDirectory, path)?;
        NativeTransactionStorage.create_directory(path)
    }

    fn create_directories(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::CreateDirectories, path)?;
        NativeTransactionStorage.create_directories(path)
    }

    fn remove_directory(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::RemoveDirectory, path)?;
        NativeTransactionStorage.remove_directory(path)
    }

    fn remove_directory_tree(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::RemoveDirectoryTree, path)?;
        NativeTransactionStorage.remove_directory_tree(path)
    }

    fn flush_directory(&mut self, path: &Path) -> io::Result<()> {
        self.check(Operation::FlushDirectory, path)?;
        NativeTransactionStorage.flush_directory(path)
    }
}
