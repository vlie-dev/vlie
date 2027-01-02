// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Advisory lock operations shared by workspace and resource coordination.

use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// How the lock file is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAccess {
    /// A missing file means no existing lock.
    Existing,
    /// Create an absent file, or open the existing one.
    Create,
    /// Reserve a fresh name; encountering an existing file is an error.
    New,
}

/// Whether a busy lock blocks the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// Wait for the exclusive lock.
    Wait,
    /// Return immediately if the lock is held.
    Try,
}

/// The result of acquiring an advisory lock file.
pub enum LockState<Guard> {
    /// The caller holds the lock for the lifetime of the guard.
    Held(Guard),
    /// Another caller holds the lock.
    Busy,
    /// An existing-only lock file has not been created.
    Missing,
}

/// I/O failure distinguishing opening a file and acquiring its lock.
#[derive(Debug)]
pub enum LockError {
    /// The lock file could not be opened.
    Open(io::Error),
    /// The opened file could not be locked.
    Acquire(io::Error),
}

impl LockError {
    pub(crate) fn at(self, path: &Path) -> anyhow::Error {
        let (error, operation) = match self {
            Self::Open(error) => (error, "opening"),
            Self::Acquire(error) => (error, "locking"),
        };
        anyhow::Error::new(error).context(format!("{operation} {}", path.display()))
    }
}

/// Opens and holds advisory locks. Dropping a guard releases its lock.
pub trait LockPort {
    /// Owned handle to an acquired lock.
    type Guard;

    /// Acquires a lock with the specified opening and waiting behavior.
    ///
    /// # Errors
    /// Opening the lock file or acquiring its lock fails.
    fn acquire(
        &self,
        path: &Path,
        access: LockAccess,
        mode: LockMode,
    ) -> Result<LockState<Self::Guard>, LockError>;
}

/// Operating-system file locks.
pub struct OsLocks;

impl LockPort for OsLocks {
    type Guard = File;

    fn acquire(
        &self,
        path: &Path,
        access: LockAccess,
        mode: LockMode,
    ) -> Result<LockState<File>, LockError> {
        let file = match File::options()
            .read(true)
            .write(true)
            .create(access == LockAccess::Create)
            .create_new(access == LockAccess::New)
            .truncate(false)
            .open(path)
        {
            Ok(file) => file,
            Err(error)
                if access == LockAccess::Existing && error.kind() == io::ErrorKind::NotFound =>
            {
                return Ok(LockState::Missing);
            }
            Err(error) => return Err(LockError::Open(error)),
        };
        match mode {
            LockMode::Wait => file.lock().map_err(LockError::Acquire)?,
            LockMode::Try => match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(LockState::Busy),
                Err(TryLockError::Error(error)) => return Err(LockError::Acquire(error)),
            },
        }
        Ok(LockState::Held(file))
    }
}
