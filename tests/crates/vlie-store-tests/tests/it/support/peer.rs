// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Acts as another process on the lock files of a store. A lock belongs to
//! the file handle that took it, so a handle of this process's own conflicts
//! with the store's as a peer's does.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use super::wait_until;

/// Open a lock file of the format directory `path`, created when missing.
pub(crate) fn lock_file(path: &Path, name: &str) -> File {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.join(name))
        .unwrap()
}

/// Hold `name` exclusively until the file drops.
pub(crate) fn hold(path: &Path, name: &str) -> File {
    let file = lock_file(path, name);
    file.try_lock().unwrap();
    file
}

/// One record of the queue of waiting writers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Waiter {
    pub(crate) ticket: u64,
    pub(crate) pid: u32,
    pub(crate) seen_ms: u64,
}

/// The queue file of waiting writers: the next ticket, then the records, each
/// of a ticket, a process and the time of its last sign of life.
pub(crate) struct Queue {
    path: PathBuf,
}

impl Queue {
    pub(crate) fn of(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    fn locked<R>(&self, f: impl FnOnce(&Path) -> R) -> R {
        let turnstile = lock_file(&self.path, "turnstile.lock");
        wait_until("a free turnstile", || turnstile.try_lock().is_ok());
        let result = f(&self.path.join("turnstile.lock"));
        turnstile.unlock().unwrap();
        result
    }

    pub(crate) fn waiters(&self) -> Vec<Waiter> {
        let bytes = self.locked(|file| std::fs::read(file).unwrap());
        let Some((_, records)) = bytes.split_first_chunk::<8>() else {
            return Vec::new();
        };
        let (records, rest) = records.as_chunks::<20>();
        assert!(rest.is_empty(), "the queue ends inside a record");
        records
            .iter()
            .map(|record| Waiter {
                ticket: u64::from_le_bytes(record[..8].try_into().unwrap()),
                pid: u32::from_le_bytes(record[8..12].try_into().unwrap()),
                seen_ms: u64::from_le_bytes(record[12..].try_into().unwrap()),
            })
            .collect()
    }

    /// Replace the queue with `waiters`, and `tail` bytes after them.
    pub(crate) fn plant(&self, waiters: &[Waiter], tail: &[u8]) {
        let next = waiters.iter().map(|waiter| waiter.ticket).max();
        let mut bytes = (next.unwrap_or_default() + 1).to_le_bytes().to_vec();
        for waiter in waiters {
            bytes.extend_from_slice(&waiter.ticket.to_le_bytes());
            bytes.extend_from_slice(&waiter.pid.to_le_bytes());
            bytes.extend_from_slice(&waiter.seen_ms.to_le_bytes());
        }
        bytes.extend_from_slice(tail);
        self.locked(|file| std::fs::write(file, bytes).unwrap());
    }

    pub(crate) fn wait_for(&self, waiters: usize) {
        wait_until("the queued writers", || self.waiters().len() >= waiters);
    }
}

/// A publisher of another process: a lock file held while it lives, and the
/// record of the retirement sequence its oldest lease began at.
pub(crate) struct Publisher {
    pub(crate) lock: PathBuf,
    pub(crate) record: PathBuf,
    held: Option<File>,
}

impl Publisher {
    /// A live publisher whose record holds `record`.
    pub(crate) fn live(path: &Path, name: &str, record: &[u8]) -> Self {
        let publishers = path.join("publishers");
        let publisher = Self {
            held: Some(hold(&publishers, &format!("p-{name}.lock"))),
            lock: publishers.join(format!("p-{name}.lock")),
            record: publishers.join(format!("p-{name}.seq")),
        };
        std::fs::write(&publisher.record, record).unwrap();
        publisher
    }

    /// End as a killed process does: the lock goes, the files stay.
    pub(crate) fn die(&mut self) {
        self.held = None;
    }
}

/// The 16 bytes that publish `sequence`, with its complement behind it.
pub(crate) fn sequence_record(sequence: u64) -> [u8; 16] {
    let mut record = [0; 16];
    record[..8].copy_from_slice(&sequence.to_le_bytes());
    record[8..].copy_from_slice(&(!sequence).to_le_bytes());
    record
}
