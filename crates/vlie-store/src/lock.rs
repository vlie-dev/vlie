// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write lock the writers of every process share (REQ-8634, REQ-8635).
//!
//! It is a file lock, which the operating system releases when its holder
//! exits however it exits, so the lock of a process that died is never stale
//! (REQ-8635). A second file lock, the turnstile, makes the wait fair: a
//! writer takes it before it polls for the write lock, so a peer that just
//! released the write lock can't take it again before the writers already
//! waiting have.

use std::fs::{File, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, MutexGuard};

/// How long a write waits for the write lock a peer holds before the store
/// runs read-only (REQ-8634).
pub(crate) const WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a write that waits for a file lock tries it again.
const POLL: Duration = Duration::from_millis(2);

/// The file whose lock serializes the writers of every process sharing one
/// store, and which names the process that holds it.
const WRITE_LOCK_FILE: &str = "writer.lock";

/// The file whose lock orders the writers that wait for the write lock.
const TURNSTILE_FILE: &str = "turnstile.lock";

/// The file waiters hold a shared lock on while polling, so a returning writer
/// yields a poll interval instead of starving a sleeping waiter under load.
const WAITERS_FILE: &str = "waiters.lock";

/// Why a lock wasn't taken.
pub(crate) enum LockError {
    /// A peer held the file lock for the whole wait.
    Contended,
    /// The file system refused.
    Io(std::io::Error),
}

impl From<std::io::Error> for LockError {
    fn from(error: std::io::Error) -> Self {
        LockError::Io(error)
    }
}

struct Files {
    writer: File,
    turnstile: File,
    waiters: File,
}

struct WaiterGuard<'a>(&'a File);

impl<'a> WaiterGuard<'a> {
    fn acquire(file: &'a File) -> Option<Self> {
        file.try_lock_shared().ok().map(|()| Self(file))
    }
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "could not release the store's waiter lock");
        }
    }
}

/// The write lock of one store directory.
pub(crate) struct WriteLocks {
    /// The mutex serializes this process's threads, which one file handle
    /// can't tell apart, and a thread waits on it without a limit.
    files: Mutex<Files>,
    writer_path: PathBuf,
}

/// The write lock, held by one writer of one process at a time.
pub(crate) struct WriterLock<'a> {
    files: MutexGuard<'a, Files>,
}

fn open(path: &Path) -> std::io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

/// Poll a file lock until it is acquired or the shared deadline expires.
pub(crate) fn lock_until(file: &File, deadline: Instant) -> Result<(), LockError> {
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(LockError::Contended);
                }
                std::thread::sleep(POLL);
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

impl WriteLocks {
    /// The locks of the store in `dir`, created when missing.
    pub(crate) fn open(dir: &Path) -> std::io::Result<Self> {
        let writer_path = dir.join(WRITE_LOCK_FILE);
        Ok(WriteLocks {
            files: Mutex::new(Files {
                writer: open(&writer_path)?,
                turnstile: open(&dir.join(TURNSTILE_FILE))?,
                waiters: open(&dir.join(WAITERS_FILE))?,
            }),
            writer_path,
        })
    }

    /// Take the write lock, waiting up to `wait` for the file locks of a
    /// peer; a thread of this process waits for the others without a limit.
    pub(crate) fn acquire(&self, wait: Duration) -> Result<WriterLock<'_>, LockError> {
        let files = self.files.lock();
        let deadline = Instant::now() + wait;
        if !wait.is_zero() {
            match files.waiters.try_lock() {
                Ok(()) => {
                    if let Err(error) = files.waiters.unlock() {
                        tracing::warn!(%error, "could not release the store's waiter lock");
                    }
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(POLL),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        let mut waiter = None;
        let turnstile = match files.turnstile.try_lock() {
            Ok(()) => Ok(()),
            Err(TryLockError::WouldBlock) => {
                if !wait.is_zero() {
                    waiter = WaiterGuard::acquire(&files.waiters);
                }
                lock_until(&files.turnstile, deadline)
            }
            Err(TryLockError::Error(error)) => Err(error.into()),
        };
        turnstile?;
        let taken = match files.writer.try_lock() {
            Ok(()) => Ok(()),
            Err(TryLockError::WouldBlock) => {
                if !wait.is_zero() && waiter.is_none() {
                    waiter = WaiterGuard::acquire(&files.waiters);
                }
                lock_until(&files.writer, deadline)
            }
            Err(TryLockError::Error(error)) => Err(error.into()),
        };
        if let Err(error) = files.turnstile.unlock() {
            tracing::warn!(%error, "could not release the store's turnstile");
        }
        drop(waiter);
        taken?;
        let held = WriterLock { files };
        held.record_holder();
        Ok(held)
    }

    /// The process that recorded itself as the holder, for a message.
    pub(crate) fn holder(&self) -> String {
        std::fs::read_to_string(&self.writer_path)
            .ok()
            .map(|pid| pid.trim().to_owned())
            .filter(|pid| !pid.is_empty())
            .unwrap_or_else(|| "unknown".to_owned())
    }
}

impl WriterLock<'_> {
    /// Write this process's id into the lock file, for a peer that waits.
    /// A failure leaves the lock held and the file naming no one.
    fn record_holder(&self) {
        let mut file: &File = &self.files.writer;
        let recorded = file
            .set_len(0)
            .and_then(|()| std::io::Seek::rewind(&mut file))
            .and_then(|()| write!(file, "{}", std::process::id()));
        if let Err(error) = recorded {
            tracing::debug!(%error, "could not record the write lock's holder");
        }
    }
}

impl Drop for WriterLock<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.files.writer.unlock() {
            tracing::warn!(%error, "could not release the store's write lock");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Far longer than any step of a test takes on a loaded machine.
    const LONG: Duration = Duration::from_secs(60);

    /// REQ-8634: a writer that releases the lock and wants it again queues
    /// behind the one already waiting. Two instances lock through their own
    /// file handles, as two processes do.
    #[test]
    fn a_waiting_writer_goes_before_the_one_that_released() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (
            WriteLocks::open(dir.path()).unwrap(),
            WriteLocks::open(dir.path()).unwrap(),
        );
        let turnstile = open(&dir.path().join(TURNSTILE_FILE)).unwrap();
        let order = Mutex::new(Vec::new());
        let take = |locks: &WriteLocks, name| {
            let held = locks.acquire(LONG);
            assert!(held.is_ok(), "{name} never got the lock");
            order.lock().push(name);
        };
        let held = first.acquire(LONG);
        assert!(held.is_ok());
        std::thread::scope(|scope| {
            scope.spawn(|| take(&second, "waiting"));
            // The second writer waits once it holds the turnstile.
            let deadline = Instant::now() + LONG;
            while turnstile.try_lock().is_ok() {
                turnstile.unlock().unwrap();
                assert!(Instant::now() < deadline, "the writer never queued");
                std::thread::sleep(POLL);
            }
            drop(held);
            take(&first, "released");
        });
        assert_eq!(*order.lock(), ["waiting", "released"]);
    }
}
