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

/// How long a write waits for the write lock a peer holds before the store
/// runs read-only (REQ-8634).
pub(crate) const WRITE_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a write that waits for a file lock tries it again.
const POLL: Duration = Duration::from_millis(2);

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

struct TurnstileGuard<'a>(&'a File);

impl<'a> TurnstileGuard<'a> {
    fn try_acquire(file: &'a File) -> Result<Self, LockError> {
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(LockError::Contended),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn acquire(file: &'a File, deadline: Instant) -> Result<Self, LockError> {
        lock_short(file, deadline)?;
        Ok(Self(file))
    }
}

impl Drop for TurnstileGuard<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "could not release the store's turnstile");
        }
    }
}

struct WaiterGuard<'a>(&'a File);

impl<'a> WaiterGuard<'a> {
    fn acquire(file: &'a File, deadline: Instant) -> Result<Self, LockError> {
        lock_shared_short(file, deadline)?;
        Ok(Self(file))
    }
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "could not release the store's waiter lock");
        }
    }
}

struct QueueTicket<'a> {
    turnstile: &'a File,
    _waiter: WaiterGuard<'a>,
    ticket: u64,
    disarmed: bool,
}

impl Drop for QueueTicket<'_> {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        let Ok(_turnstile) =
            TurnstileGuard::acquire(self.turnstile, Instant::now() + DROP_LOCK_TIMEOUT)
        else {
            return;
        };
        if let Ok(mut queue) = read_queue(self.turnstile)
            && queue.remove(self.ticket)
            && let Err(error) = write_queue(self.turnstile, &queue)
        {
            tracing::debug!(%error, "could not remove timed-out waiter from the store queue");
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
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.trim_start().chars().next())
            .is_some_and(|state| matches!(state, 'Z' | 'X' | 'x')),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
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
    if bytes.len() < QUEUE_HEADER_LEN {
        return Ok(Queue::empty());
    }
    let header: [u8; 8] = bytes[..QUEUE_HEADER_LEN].try_into().unwrap_or([0; 8]);
    let mut next_ticket = u64::from_le_bytes(header).max(1);
    let mut entries = Vec::new();
    let (chunks, _) = bytes[QUEUE_HEADER_LEN..].as_chunks::<QUEUE_ENTRY_LEN>();
    for chunk in chunks {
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
    if !holding_waiter {
        match waiters.try_lock() {
            Ok(()) => {
                if let Err(error) = waiters.unlock() {
                    tracing::warn!(%error, "could not release the store's waiter lock");
                }
                queue.entries.clear();
                return Ok(true);
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    let before = queue.entries.len();
    queue.entries.retain(|entry| {
        keep_ticket == Some(entry.ticket)
            || (pid_alive(entry.pid) && now.saturating_sub(entry.seen_ms) < STALE_WAITER_MS)
    });
    Ok(queue.entries.len() != before)
}

/// Poll an exclusive file lock briefly with spins/yields before falling back to
/// [`lock_until`], for locks held only across in-memory file metadata updates.
fn lock_short(file: &File, deadline: Instant) -> Result<(), LockError> {
    for spin in 0..16 {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(LockError::Contended);
                }
                if spin < 8 {
                    std::hint::spin_loop();
                } else {
                    std::thread::yield_now();
                }
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    lock_until(file, deadline)
}

/// Poll a shared file lock briefly with spins/yields before sleeping.
fn lock_shared_short(file: &File, deadline: Instant) -> Result<(), LockError> {
    for spin in 0..16 {
        match file.try_lock_shared() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(LockError::Contended);
                }
                if spin < 8 {
                    std::hint::spin_loop();
                } else {
                    std::thread::yield_now();
                }
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    loop {
        match file.try_lock_shared() {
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
        let my_pid = std::process::id();

        let mut ticket = {
            let turnstile = if wait.is_zero() {
                TurnstileGuard::try_acquire(&files.turnstile)?
            } else {
                TurnstileGuard::acquire(&files.turnstile, deadline)?
            };
            let now = now_ms();
            let mut queue = read_queue(&files.turnstile)?;
            let dirty = prune_queue(&mut queue, &files.waiters, false, None, now)?;
            if queue.entries.is_empty() {
                match files.writer.try_lock() {
                    Ok(()) => {
                        if dirty {
                            write_queue(&files.turnstile, &queue)?;
                        }
                        drop(turnstile);
                        let held = WriterLock { files };
                        held.record_holder();
                        return Ok(held);
                    }
                    Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(error)) => return Err(error.into()),
                }
            }
            if wait.is_zero() {
                if dirty {
                    write_queue(&files.turnstile, &queue)?;
                }
                return Err(LockError::Contended);
            }
            let waiter = WaiterGuard::acquire(&files.waiters, deadline)?;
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
            let turnstile = TurnstileGuard::acquire(&files.turnstile, deadline)?;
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
            if queue.is_head(ticket.ticket) {
                match files.writer.try_lock() {
                    Ok(()) => {
                        queue.remove(ticket.ticket);
                        write_queue(&files.turnstile, &queue)?;
                        ticket.disarmed = true;
                        drop(turnstile);
                        drop(ticket);
                        let held = WriterLock { files };
                        held.record_holder();
                        return Ok(held);
                    }
                    Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(error)) => return Err(error.into()),
                }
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

/// Record the identity of the process that acquired the writer lock.
pub(super) fn record_holder(mut file: &File) -> std::io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    write!(file, "{}", std::process::id())
}

impl WriterLock<'_> {
    /// Write this process's id into the lock file, for a peer that waits.
    /// A failure leaves the lock held and the file naming no one.
    fn record_holder(&self) {
        let recorded = record_holder(&self.files.writer);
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

    fn wait_for_queue_len(dir: &Path, expected: usize) {
        let turnstile = open(&dir.join(TURNSTILE_FILE)).unwrap();
        let deadline = Instant::now() + LONG;
        loop {
            let guard = TurnstileGuard::acquire(&turnstile, deadline);
            assert!(guard.is_ok(), "turnstile stayed locked");
            let len = read_queue(&turnstile).unwrap().entries.len();
            drop(guard);
            if len >= expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "expected {expected} queued writers, saw {len}"
            );
            std::thread::sleep(POLL);
        }
    }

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
            wait_for_queue_len(dir.path(), 1);
            drop(held);
            take(&first, "released");
        });
        assert_eq!(*order.lock(), ["waiting", "released"]);
    }

    /// REQ-8634: multiple queued writers acquire the write lock in strict FIFO
    /// arrival order, even when the releasing writer immediately re-enters.
    #[test]
    fn queued_writers_acquire_in_fifo_order() {
        let dir = tempfile::tempdir().unwrap();
        let first = WriteLocks::open(dir.path()).unwrap();
        let second = WriteLocks::open(dir.path()).unwrap();
        let third = WriteLocks::open(dir.path()).unwrap();
        let order = Mutex::new(Vec::new());
        let take = |locks: &WriteLocks, name| {
            let held = locks.acquire(LONG);
            assert!(held.is_ok(), "{name} never got the lock");
            order.lock().push(name);
        };
        let held = first.acquire(LONG);
        assert!(held.is_ok());
        std::thread::scope(|scope| {
            scope.spawn(|| take(&second, "second"));
            wait_for_queue_len(dir.path(), 1);
            scope.spawn(|| take(&third, "third"));
            wait_for_queue_len(dir.path(), 2);
            drop(held);
            take(&first, "first-again");
        });
        assert_eq!(*order.lock(), ["second", "third", "first-again"]);
    }

    /// REQ-8635: orphaned queue entries left behind by a killed waiter whose
    /// `waiters.lock` was released by the OS are cleared immediately.
    #[test]
    fn a_dead_waiter_in_the_queue_is_cleared_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let locks = WriteLocks::open(dir.path()).unwrap();
        let turnstile = open(&dir.path().join(TURNSTILE_FILE)).unwrap();
        let mut orphaned = Queue::empty();
        orphaned.push(u32::MAX - 1, now_ms());
        write_queue(&turnstile, &orphaned).unwrap();

        let started = Instant::now();
        let held = locks.acquire(WRITE_LOCK_TIMEOUT);
        assert!(held.is_ok(), "orphaned queue entry blocked acquire");
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "clearing dead waiter took {:?}",
            started.elapsed()
        );
        assert!(read_queue(&turnstile).unwrap().entries.is_empty());
    }

    /// REQ-8634: a zero-wait read-only probe does not cut ahead of a queued
    /// writer once the previous holder releases `writer.lock`.
    #[test]
    fn a_read_only_probe_respects_a_queued_writer() {
        let dir = tempfile::tempdir().unwrap();
        let first = WriteLocks::open(dir.path()).unwrap();
        let queued = WriteLocks::open(dir.path()).unwrap();
        let probe = WriteLocks::open(dir.path()).unwrap();

        let held = first.acquire(LONG);
        assert!(held.is_ok());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let acquired = queued.acquire(LONG);
                assert!(acquired.is_ok());
            });
            wait_for_queue_len(dir.path(), 1);
            drop(held);
            assert!(matches!(
                probe.acquire(Duration::ZERO),
                Err(LockError::Contended)
            ));
        });
    }
}
