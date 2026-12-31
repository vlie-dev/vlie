// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The stub cache's writer (REQ-3114): `lookup_class_stub` hands each stub
//! that is not stored yet, `jar_class_index` each archive index it built, and
//! `jdk_module_descriptors_for_archive` each JDK's decoded module
//! descriptors, to one background thread and returns, so no query opens or
//! writes the store, and the thread commits every stub that waits in one
//! write transaction.
//!
//! The cache is best effort: a stub or descriptor list whose write never
//! lands is decoded again by the next process. A process that wants them on
//! disk before it exits calls [`flush_stub_cache`].

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use smol_str::SmolStr;

use crate::class_stub::ClassStub;
use crate::disk_cache;
use crate::jar::JarClassIndex;
use crate::jdk_modules::ModuleDescriptor;
use crate::symbol_cache::{ArchiveEntry, ArchiveValue, write_archive_values};

/// The most stubs one write transaction commits, so a reader of another
/// process never waits behind one long transaction.
const BATCH: usize = 1024;

/// Maximum pending writes, in addition to the batch the writer holds.
const QUEUE_CAPACITY: usize = 4096;

/// One queued write: `stub`, the class `class` of the archive hashed `hash`,
/// for the cache under `dir`, which every stub of one cache shares rather
/// than each holding a copy of the path.
struct Write {
    hash: [u8; 16],
    class: SmolStr,
    stub: Arc<ClassStub>,
    dir: Arc<Path>,
}

/// One queued write of a JDK's module descriptors, under the fingerprint
/// `jdk_modules` computes for the archive, for the cache under `dir`.
struct JdkModulesWrite {
    fingerprint: u64,
    descriptors: Arc<[ModuleDescriptor]>,
    dir: Arc<Path>,
}

/// One queued archive index: `index`, built from the archive hashed `hash`
/// as Java release `release` sees it, for the shared user cache.
struct IndexWrite {
    hash: [u8; 16],
    release: Option<u16>,
    index: Arc<JarClassIndex>,
}

/// One queued value read out of the classes of the archive hashed `hash`, as
/// Java release `release` and source set `source_set` see it, for the shared
/// user cache.
struct ArchiveWrite {
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<SmolStr>,
    value: ArchiveValue,
}

enum Message {
    Write(Write),
    Archive(ArchiveWrite),
    JdkModules(JdkModulesWrite),
    Index(IndexWrite),
}

/// A bounded queue of best-effort writes. A flush waits on counts of
/// accepted and completed writes, so it needs no place in the queue.
#[derive(Default)]
struct Queue {
    state: Mutex<QueueState>,
    available: Condvar,
    completed: Condvar,
}

#[derive(Default)]
struct QueueState {
    pending: VecDeque<Message>,
    accepted: u64,
    completed: u64,
    closed: bool,
}

impl Queue {
    fn push(&self, message: Message) -> bool {
        let mut state = self.state.lock();
        if state.closed || state.pending.len() >= QUEUE_CAPACITY {
            return false;
        }
        state.pending.push_back(message);
        state.accepted += 1;
        self.available.notify_one();
        true
    }

    fn take_batch(&self) -> Vec<Message> {
        let mut state = self.state.lock();
        while state.pending.is_empty() {
            self.available.wait(&mut state);
        }
        let count = state.pending.len().min(BATCH);
        state.pending.drain(..count).collect()
    }

    fn complete(&self, count: usize) {
        let mut state = self.state.lock();
        state.completed += count as u64;
        self.completed.notify_all();
    }

    fn flush(&self, limit: Option<Duration>) {
        let deadline = limit.map(|duration| Instant::now() + duration);
        let mut state = self.state.lock();
        let target = state.accepted;
        while state.completed < target && !state.closed {
            if let Some(deadline) = deadline {
                if self.completed.wait_until(&mut state, deadline).timed_out() {
                    break;
                }
            } else {
                self.completed.wait(&mut state);
            }
        }
    }
}

/// Releases pending writes and wakes flush callers if the worker unwinds.
struct Worker(Arc<Queue>);

impl Drop for Worker {
    fn drop(&mut self) {
        let mut state = self.0.state.lock();
        state.closed = true;
        state.pending.clear();
        self.0.completed.notify_all();
    }
}

/// The writer thread's queue, or `None` when the thread didn't start.
fn writer() -> Option<&'static Queue> {
    static WRITER: OnceLock<Option<Arc<Queue>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let queue = Arc::new(Queue::default());
            let worker = Worker(queue.clone());
            match std::thread::Builder::new()
                .name("vlie-stub-cache".to_owned())
                .spawn(move || run(&worker.0))
            {
                Ok(_) => Some(queue),
                Err(e) => {
                    tracing::debug!("the stub cache writer didn't start: {e}");
                    None
                }
            }
        })
        .as_deref()
}

/// Queue `stub` for the cache under `dir`; `false` when admission fails.
pub(crate) fn queue(hash: [u8; 16], class: &str, stub: Arc<ClassStub>, dir: Arc<Path>) -> bool {
    writer().is_some_and(|writer| {
        writer.push(Message::Write(Write {
            hash,
            class: SmolStr::from(class),
            stub,
            dir,
        }))
    })
}

/// Queue `descriptors`, a JDK's decoded module descriptors with
/// `fingerprint`, for the cache under `dir`.
pub(crate) fn queue_jdk_modules(
    fingerprint: u64,
    descriptors: Arc<[ModuleDescriptor]>,
    dir: Arc<Path>,
) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::JdkModules(JdkModulesWrite {
            fingerprint,
            descriptors,
            dir,
        }));
    }
}

/// Queue `index`, the class index of the archive hashed `hash` at
/// `release`, for the shared user cache.
pub(crate) fn queue_index(hash: [u8; 16], release: Option<u16>, index: Arc<JarClassIndex>) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::Index(IndexWrite {
            hash,
            release,
            index,
        }));
    }
}

/// Queue `value`, read out of the archive hashed `hash` at `release` and
/// `source_set`, for the shared user cache.
pub(crate) fn queue_archive_value(
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<SmolStr>,
    value: ArchiveValue,
) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::Archive(ArchiveWrite {
            hash,
            release,
            source_set,
            value,
        }));
    }
}

/// Wait until every entry queued so far is in the cache, as a process does
/// before it exits so the next one starts warm. The wait ends after two
/// seconds, because another process can hold the cache's write lock, and a
/// language server exits within five seconds of losing its client
/// (REQ-9959).
pub fn flush_stub_cache() {
    flush(Some(FLUSH_WAIT));
}

/// Wait for all writes queued before this call, used during explicit daemon
/// maintenance and shutdown.
pub fn drain_stub_cache() {
    flush(None);
}

/// The longest [`flush_stub_cache`] waits.
const FLUSH_WAIT: Duration = Duration::from_secs(2);

/// Wait until every stub queued so far is in the cache, or until `limit`
/// passes when one is given.
pub(crate) fn flush(limit: Option<Duration>) {
    if let Some(writer) = writer() {
        writer.flush(limit);
    }
}

/// The writer thread: commit a bounded batch, then advance the number of
/// completed writes so flush callers can observe their own queue prefix.
fn run(queue: &Queue) {
    loop {
        let batch = queue.take_batch();
        let count = batch.len();
        let mut writes = Vec::new();
        let mut descriptor_writes = Vec::new();
        let mut indexes = Vec::new();
        let mut archives = Vec::new();
        for message in batch {
            match message {
                Message::Write(write) => writes.push(write),
                Message::JdkModules(write) => descriptor_writes.push(write),
                Message::Index(index) => indexes.push(index),
                Message::Archive(write) => archives.push(write),
            }
        }
        commit(writes);
        commit_indexes(&indexes);
        commit_archives(&archives);
        for write in descriptor_writes {
            if let Err(e) = disk_cache::write_jdk_module_descriptors(
                write.fingerprint,
                &write.descriptors,
                &write.dir,
            ) {
                tracing::debug!("JDK module descriptor cache write error: {e}");
            }
        }
        queue.complete(count);
    }
}

/// Commit `writes`, one transaction for each cache directory they name.
fn commit(mut writes: Vec<Write>) {
    writes.sort_by(|a, b| a.dir.cmp(&b.dir));
    for group in writes.chunk_by(|a, b| a.dir == b.dir) {
        let dir = &group[0].dir;
        let stubs: Vec<_> = group
            .iter()
            .map(|w| (w.hash, w.class.as_str(), &*w.stub))
            .collect();
        if let Err(e) = disk_cache::write_class_stubs_to_cache(&stubs, dir) {
            tracing::debug!("stub cache write error: {e}");
        }
    }
}

/// Commit `indexes` to the shared user cache in one transaction.
fn commit_indexes(indexes: &[IndexWrite]) {
    if indexes.is_empty() {
        return;
    }
    let indexes: Vec<_> = indexes
        .iter()
        .map(|w| (w.hash, w.release, &*w.index))
        .collect();
    if let Err(e) = disk_cache::write_archive_indexes(&indexes) {
        tracing::debug!("archive index cache write error: {e}");
    }
}

/// Commit `archives` to the shared user cache in one transaction.
fn commit_archives(archives: &[ArchiveWrite]) {
    if archives.is_empty() {
        return;
    }
    let entries: Vec<_> = archives
        .iter()
        .map(|w| ArchiveEntry {
            hash: w.hash,
            release: w.release,
            source_set: w.source_set.as_deref(),
            value: &w.value,
        })
        .collect();
    if let Err(e) = write_archive_values(&entries) {
        tracing::debug!("archive value cache write error: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_write_queue_refuses_work_without_waiting() {
        let queue = Queue::default();
        let message = || {
            Message::Archive(ArchiveWrite {
                hash: [0; 16],
                release: None,
                source_set: None,
                value: ArchiveValue::KotlinClasses(true),
            })
        };
        for _ in 0..QUEUE_CAPACITY {
            assert!(queue.push(message()));
        }
        assert!(!queue.push(message()));
        let batch = queue.take_batch();
        assert_eq!(batch.len(), BATCH);
        assert!(queue.push(message()));
        queue.complete(batch.len());
        let state = queue.state.lock();
        assert_eq!(state.pending.len(), QUEUE_CAPACITY - BATCH + 1);
        assert_eq!(state.accepted - state.completed, state.pending.len() as u64);
    }

    /// REQ-3114: a queued stub reaches the cache once the writer flushes.
    /// The test waits for the flush itself, because the exit-time deadline
    /// of [`flush_stub_cache`] can pass first on a loaded machine.
    #[test]
    fn a_queued_stub_is_on_disk_after_a_flush() {
        let dir = tempfile::tempdir().unwrap();
        let stub = Arc::new(ClassStub::new(SmolStr::from("q.Queued")));
        assert!(queue(
            [7; 16],
            "q.Queued",
            stub.clone(),
            Arc::from(dir.path())
        ));
        flush(None);
        let read = disk_cache::read_class_stub_from_cache([7; 16], "q.Queued", dir.path());
        assert_eq!(read.unwrap().as_ref(), Some(&*stub));
    }
}
