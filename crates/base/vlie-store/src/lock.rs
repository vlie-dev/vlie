// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The write lock the writers of every process share (REQ-8634, REQ-8635).
//!
//! It is a file lock, which the operating system releases when its holder
//! exits however it exits, so the lock of a process that died is never stale
//! (REQ-8635). A short-lived turnstile file lock guards an ordered FIFO queue
//! of waiting writers, while each queued writer holds a shared lock on
//! `waiters.lock` and refreshes a heartbeat so a returning writer cannot jump
//! ahead of a sleeping peer under heavy scheduler load, and a crashed waiter is
//! cleared promptly.

use std::fs::{File, TryLockError};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, MutexGuard};

use crate::StoreError;

/// How long a write waits for the write lock a peer holds before the store
/// runs read-only, unless its options say otherwise (REQ-8634).
pub(crate) const WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a write that waits for a file lock tries it again.
const POLL: Duration = Duration::from_millis(2);

/// How many tries for a lock held only across one small file update follow
/// each other without a sleep.
const QUICK_TRIES: u32 = 16;

/// How often a queued writer refreshes its queue heartbeat timestamp.
const HEARTBEAT_REFRESH_MS: u64 = 200;

/// How long an unrefreshed queue entry stays before another queued writer
/// treats it as stale when process-liveness checks cannot rule out a zombie.
const STALE_WAITER_MS: u64 = 1_500;

/// How long a dropping queue ticket waits to lock the short-lived turnstile
/// file in order to remove its own entry.
const DROP_LOCK_TIMEOUT: Duration = Duration::from_millis(200);

/// Bytes of header (`next_ticket: u64`) in the turnstile queue file.
const QUEUE_HEADER_LEN: usize = 8;

/// Bytes per queued waiter (`ticket: u64`, `pid: u32`, `seen_ms: u64`).
const QUEUE_ENTRY_LEN: usize = 20;

/// The file whose lock serializes the writers of every process sharing one
/// store, and which names the process that holds it.
pub(super) const WRITE_LOCK_FILE: &str = "writer.lock";

/// The file whose short-lived lock guards the FIFO queue of waiting writers.
const TURNSTILE_FILE: &str = "turnstile.lock";

/// The file queued writers hold a shared lock on while waiting, so a new
/// arrival can clear orphaned queue entries immediately when no waiter lives.
const WAITERS_FILE: &str = "waiters.lock";

/// Why a lock wasn't taken.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LockError {
    /// A peer held the file lock for the whole wait.
    #[error("a peer holds the lock")]
    Contended,
    /// The file system refused.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Whether a try took the lock, as opposed to a peer holding it.
fn taken(attempt: Result<(), TryLockError>) -> std::io::Result<bool> {
    match attempt {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Repeat `attempt` until it takes its lock or `deadline` passes. The first
/// `quick` tries only yield to another thread in between.
fn poll(
    deadline: Instant,
    mut quick: u32,
    mut attempt: impl FnMut() -> Result<(), TryLockError>,
) -> Result<(), LockError> {
    while !taken(attempt())? {
        if Instant::now() >= deadline {
            return Err(LockError::Contended);
        }
        if quick > 0 {
            quick -= 1;
            std::thread::yield_now();
        } else {
            std::thread::sleep(POLL);
        }
    }
    Ok(())
}

/// Build a deadline without overflowing the monotonic clock.
pub(crate) fn deadline(wait: Duration) -> std::io::Result<Instant> {
    Instant::now().checked_add(wait).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "store lock wait exceeds the monotonic clock",
        )
    })
}

/// Poll an exclusive file lock until it is taken or `deadline` passes.
pub(crate) fn lock_until(file: &File, deadline: Instant) -> Result<(), LockError> {
    poll(deadline, 0, || file.try_lock())
}

struct Files {
    writer: File,
    turnstile: File,
    waiters: File,
}

#[derive(Clone, Copy)]
struct QueueEntry {
    ticket: u64,
    pid: u32,
    seen_ms: u64,
}

struct Queue {
    next_ticket: u64,
    entries: Vec<QueueEntry>,
}

impl Queue {
    fn empty() -> Self {
        Self {
            next_ticket: 1,
            entries: Vec::new(),
        }
    }

    fn push(&mut self, pid: u32, now: u64) -> u64 {
        let ticket = self.next_ticket.max(1);
        self.next_ticket = ticket.wrapping_add(1).max(1);
        self.entries.push(QueueEntry {
            ticket,
            pid,
            seen_ms: now,
        });
        ticket
    }

    fn is_head(&self, ticket: u64) -> bool {
        self.entries
            .first()
            .is_some_and(|entry| entry.ticket == ticket)
    }

    fn remove(&mut self, ticket: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.ticket != ticket);
        self.entries.len() != before
    }
}

/// A file lock this thread took, released on drop.
struct FileLock<'a>(&'a File);

impl<'a> FileLock<'a> {
    fn exclusive(file: &'a File, deadline: Instant) -> Result<Self, LockError> {
        poll(deadline, QUICK_TRIES, || file.try_lock())?;
        Ok(Self(file))
    }

    fn shared(file: &'a File, deadline: Instant) -> Result<Self, LockError> {
        poll(deadline, QUICK_TRIES, || file.try_lock_shared())?;
        Ok(Self(file))
    }
}

impl Drop for FileLock<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "could not release a lock file of the store");
        }
    }
}

struct QueueTicket<'a> {
    turnstile: &'a File,
    _waiter: FileLock<'a>,
    ticket: u64,
    disarmed: bool,
}

impl QueueTicket<'_> {
    /// Take this waiter's entry out of the queue.
    fn leave(&self) -> Result<(), LockError> {
        let deadline = deadline(DROP_LOCK_TIMEOUT)?;
        let _turnstile = FileLock::exclusive(self.turnstile, deadline)?;
        let mut queue = read_queue(self.turnstile)?;
        if queue.remove(self.ticket) {
            write_queue(self.turnstile, &queue)?;
        }
        Ok(())
    }
}

impl Drop for QueueTicket<'_> {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        // An entry this leaves behind goes stale.
        if let Err(error) = self.leave() {
            tracing::debug!(%error, "could not remove a waiter from the store queue");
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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(target_os = "linux")]
fn is_linux_zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.trim_start().chars().next())
            .is_some_and(|state| matches!(state, 'Z' | 'X' | 'x'))
    })
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: `kill(pid, 0)` delivers no signal and only checks whether `pid` exists.
        let rc = unsafe { libc::kill(raw_pid, 0) };
        if rc == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            return false;
        }
        #[cfg(target_os = "linux")]
        if is_linux_zombie(pid) {
            return false;
        }
        true
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

fn read_queue(mut file: &File) -> std::io::Result<Queue> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let Some((header, records)) = bytes.split_first_chunk::<QUEUE_HEADER_LEN>() else {
        return Ok(Queue::empty());
    };
    let mut next_ticket = u64::from_le_bytes(*header).max(1);
    let mut entries = Vec::new();
    // A record cut short by a writer that died is no record.
    for chunk in records.as_chunks::<QUEUE_ENTRY_LEN>().0 {
        let ticket = u64::from_le_bytes([
            chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
        ]);
        let pid = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
        let seen_ms = u64::from_le_bytes([
            chunk[12], chunk[13], chunk[14], chunk[15], chunk[16], chunk[17], chunk[18], chunk[19],
        ]);
        if ticket == 0 {
            continue;
        }
        next_ticket = next_ticket.max(ticket.saturating_add(1));
        entries.push(QueueEntry {
            ticket,
            pid,
            seen_ms,
        });
    }
    Ok(Queue {
        next_ticket,
        entries,
    })
}

fn write_queue(mut file: &File, queue: &Queue) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(QUEUE_HEADER_LEN + queue.entries.len() * QUEUE_ENTRY_LEN);
    buf.extend_from_slice(&queue.next_ticket.to_le_bytes());
    for entry in &queue.entries {
        buf.extend_from_slice(&entry.ticket.to_le_bytes());
        buf.extend_from_slice(&entry.pid.to_le_bytes());
        buf.extend_from_slice(&entry.seen_ms.to_le_bytes());
    }
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&buf)?;
    file.set_len(buf.len() as u64)?;
    Ok(())
}

fn prune_queue(
    queue: &mut Queue,
    waiters: &File,
    holding_waiter: bool,
    keep_ticket: Option<u64>,
    now: u64,
) -> Result<bool, LockError> {
    if queue.entries.is_empty() {
        return Ok(false);
    }
    if !holding_waiter && taken(waiters.try_lock())? {
        drop(FileLock(waiters));
        queue.entries.clear();
        return Ok(true);
    }
    let before = queue.entries.len();
    queue.entries.retain(|entry| {
        keep_ticket == Some(entry.ticket)
            || (pid_alive(entry.pid) && now.saturating_sub(entry.seen_ms) < STALE_WAITER_MS)
    });
    Ok(queue.entries.len() != before)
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
        let deadline = deadline(wait)?;
        let my_pid = std::process::id();

        let mut ticket = {
            let turnstile = FileLock::exclusive(&files.turnstile, deadline)?;
            let now = now_ms();
            let mut queue = read_queue(&files.turnstile)?;
            if prune_queue(&mut queue, &files.waiters, false, None, now)? {
                write_queue(&files.turnstile, &queue)?;
            }
            if queue.entries.is_empty() && taken(files.writer.try_lock())? {
                drop(turnstile);
                return Ok(WriterLock::recorded(files));
            }
            if wait.is_zero() {
                return Err(LockError::Contended);
            }
            let waiter = FileLock::shared(&files.waiters, deadline)?;
            let my_ticket = queue.push(my_pid, now);
            write_queue(&files.turnstile, &queue)?;
            drop(turnstile);
            QueueTicket {
                turnstile: &files.turnstile,
                _waiter: waiter,
                ticket: my_ticket,
                disarmed: false,
            }
        };

        loop {
            std::thread::sleep(POLL);
            let turnstile = FileLock::exclusive(&files.turnstile, deadline)?;
            let now = now_ms();
            let mut queue = read_queue(&files.turnstile)?;
            let mut dirty =
                prune_queue(&mut queue, &files.waiters, true, Some(ticket.ticket), now)?;
            match queue
                .entries
                .iter_mut()
                .find(|entry| entry.ticket == ticket.ticket)
            {
                Some(entry) => {
                    if now.saturating_sub(entry.seen_ms) >= HEARTBEAT_REFRESH_MS {
                        entry.seen_ms = now;
                        dirty = true;
                    }
                }
                None => {
                    ticket.ticket = queue.push(my_pid, now);
                    dirty = true;
                }
            }
            if queue.is_head(ticket.ticket) && taken(files.writer.try_lock())? {
                queue.remove(ticket.ticket);
                if let Err(error) = write_queue(&files.turnstile, &queue) {
                    // No guard holds the write lock yet, and a peer would wait
                    // for it until this process ends.
                    drop(FileLock(&files.writer));
                    return Err(error.into());
                }
                ticket.disarmed = true;
                drop(turnstile);
                drop(ticket);
                return Ok(WriterLock::recorded(files));
            }
            if dirty {
                write_queue(&files.turnstile, &queue)?;
            }
            drop(turnstile);
            if Instant::now() >= deadline {
                return Err(LockError::Contended);
            }
        }
    }

    /// The process that recorded itself as the holder, for a message.
    pub(crate) fn holder(&self) -> String {
        read_holder(&self.writer_path)
    }
}

/// The process named in a held lock file, if it has recorded its identity.
pub(super) fn read_holder(path: &Path) -> String {
    std::fs::read_to_string(path)
        .ok()
        .map(|pid| pid.trim().to_owned())
        .filter(|pid| !pid.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The error of a maintenance operation that the lock at `path` refused.
pub(super) fn refused(error: TryLockError, path: &Path) -> StoreError {
    match error {
        TryLockError::WouldBlock => StoreError::ReadOnly {
            holder: read_holder(path),
        },
        TryLockError::Error(error) => error.into(),
    }
}

/// Record the identity of the process that acquired the writer lock.
pub(super) fn record_holder(mut file: &File) -> std::io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    write!(file, "{}", std::process::id())
}

impl<'a> WriterLock<'a> {
    /// The lock `files` hold now, with this process's id written into the lock
    /// file, for a peer that waits. A failure leaves the lock held and the
    /// file naming no one.
    fn recorded(files: MutexGuard<'a, Files>) -> Self {
        let held = Self { files };
        if let Err(error) = record_holder(&held.files.writer) {
            tracing::debug!(%error, "could not record the write lock's holder");
        }
        held
    }
}

impl Drop for WriterLock<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.files.writer.unlock() {
            tracing::warn!(%error, "could not release the store's write lock");
        }
    }
}
