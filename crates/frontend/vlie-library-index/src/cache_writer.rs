// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The stub cache's writer (REQ-3114): `lookup_class_stub` hands each stub
//! that is not stored yet, `jar_class_index` each archive index it built, and
//! `jdk_module_descriptors_for_archive` each JDK's decoded module
//! descriptors, to one background thread and returns, so no query opens or
//! writes the store, and the thread commits every stub that waits in one
//! write transaction.
//!
//! Every queued write carries a mandatory [`PublisherLease`](vlie_store::PublisherLease) acquired before
//! producing its content, keeping the underlying store open and preventing
//! premature pruning of archive retirement markers until the write commits or
//! is abandoned. Archive writes also carry the archive's location identity so
//! commit transactions reject stale snapshots whose location has moved on even
//! after a retirement marker has been pruned.
//!
//! The cache is best effort: a stub or descriptor list whose write never
//! lands is decoded again by the next process. A process that wants them on
//! disk before it exits calls [`flush_stub_cache`].

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use smol_str::SmolStr;
use vlie_store::PublisherLease;

use crate::disk_cache::{self, ArchiveIndexEntry, StubEntry};
use crate::symbol_cache::{ArchiveEntry, ArchiveValue, write_archive_values_with_leases};
use vlie_binary_archives::ModuleDescriptor;
use vlie_binary_archives::jar::JarClassIndex;
use vlie_binary_declarations::class_stub::ClassStub;

/// The most stubs one write transaction commits, so a reader of another
/// process never waits behind one long transaction.
pub const BATCH: usize = 1024;

/// Maximum pending writes, in addition to the batch the writer holds.
pub const QUEUE_CAPACITY: usize = 4096;

/// One queued write: `stub`, the class `class` of the archive at `location`
/// hashed `hash`, together with its mandatory `publisher` lease.
pub struct Write {
    pub location: Option<[u8; 16]>,
    pub hash: [u8; 16],
    pub class: SmolStr,
    pub stub: Arc<ClassStub>,
    pub publisher: PublisherLease,
}

/// One queued write of a JDK's module descriptors, under the fingerprint
/// `jdk_modules` computes for the archive.
pub struct JdkModulesWrite {
    pub fingerprint: u64,
    pub descriptors: Arc<[ModuleDescriptor]>,
    pub publisher: PublisherLease,
}

/// One queued archive index: `index`, built from the archive at `location`
/// hashed `hash` as Java release `release` sees it.
pub struct IndexWrite {
    pub location: Option<[u8; 16]>,
    pub hash: [u8; 16],
    pub release: Option<u16>,
    pub index: Arc<JarClassIndex>,
    pub publisher: PublisherLease,
}

/// One queued value read out of the classes of the archive at `location`
/// hashed `hash`, as Java release `release` and source set `source_set` see
/// it.
pub struct ArchiveWrite {
    pub location: Option<[u8; 16]>,
    pub hash: [u8; 16],
    pub release: Option<u16>,
    pub source_set: Option<SmolStr>,
    pub value: ArchiveValue,
    pub publisher: PublisherLease,
}

pub enum Message {
    Write(Write),
    Archive(ArchiveWrite),
    JdkModules(JdkModulesWrite),
    Index(IndexWrite),
}

/// A bounded queue of best-effort writes. A flush waits on counts of
/// accepted and completed writes, so it needs no place in the queue.
#[derive(Default)]
pub struct Queue {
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
    /// Pending queue length and accepted/completed work counters.
    pub fn counts(&self) -> (usize, u64, u64) {
        let state = self.state.lock();
        (state.pending.len(), state.accepted, state.completed)
    }

    pub fn push(&self, message: Message) -> bool {
        let mut state = self.state.lock();
        if state.closed || state.pending.len() >= QUEUE_CAPACITY {
            return false;
        }
        state.pending.push_back(message);
        state.accepted += 1;
        self.available.notify_one();
        true
    }

    pub fn take_batch(&self) -> Vec<Message> {
        let mut state = self.state.lock();
        while state.pending.is_empty() {
            self.available.wait(&mut state);
        }
        let count = state.pending.len().min(BATCH);
        state.pending.drain(..count).collect()
    }

    pub fn complete(&self, count: usize) {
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

/// Queue `stub` for the store owned by `publisher`, carrying `location` so the
/// commit transaction rejects stale snapshots whose location was updated;
/// `false` when admission fails.
pub fn queue(
    location: Option<[u8; 16]>,
    hash: [u8; 16],
    class: &str,
    stub: Arc<ClassStub>,
    publisher: PublisherLease,
) -> bool {
    writer().is_some_and(|writer| {
        writer.push(Message::Write(Write {
            location,
            hash,
            class: SmolStr::from(class),
            stub,
            publisher,
        }))
    })
}

/// Queue `descriptors`, a JDK's decoded module descriptors with `fingerprint`,
/// for the store owned by `publisher`.
pub(crate) fn queue_jdk_modules(
    fingerprint: u64,
    descriptors: Arc<[ModuleDescriptor]>,
    publisher: PublisherLease,
) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::JdkModules(JdkModulesWrite {
            fingerprint,
            descriptors,
            publisher,
        }));
    }
}

/// Queue `index`, the class index of the archive at `location` hashed `hash`
/// at `release`, for the store owned by `publisher`.
pub(crate) fn queue_index(
    location: Option<[u8; 16]>,
    hash: [u8; 16],
    release: Option<u16>,
    index: Arc<JarClassIndex>,
    publisher: PublisherLease,
) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::Index(IndexWrite {
            location,
            hash,
            release,
            index,
            publisher,
        }));
    }
}

/// Queue `value`, read out of the archive at `location` hashed `hash` at
/// `release` and `source_set`, for the store owned by `publisher`.
pub(crate) fn queue_archive_value(
    location: Option<[u8; 16]>,
    hash: [u8; 16],
    release: Option<u16>,
    source_set: Option<SmolStr>,
    value: ArchiveValue,
    publisher: PublisherLease,
) {
    if let Some(writer) = writer() {
        let _ = writer.push(Message::Archive(ArchiveWrite {
            location,
            hash,
            release,
            source_set,
            value,
            publisher,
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
pub fn flush(limit: Option<Duration>) {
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
        commit_indexes(indexes);
        commit_archives(archives);
        for write in descriptor_writes {
            if let Err(e) = disk_cache::write_jdk_module_descriptors_with_lease(
                write.fingerprint,
                &write.descriptors,
                write.publisher,
            ) {
                tracing::debug!("JDK module descriptor cache write error: {e}");
            }
        }
        queue.complete(count);
    }
}

fn store_key(publisher: &PublisherLease) -> usize {
    Arc::as_ptr(publisher.store()) as usize
}

/// Commit `writes`, one transaction for each distinct open store instance.
fn commit(mut writes: Vec<Write>) {
    writes.sort_by_key(|w| store_key(&w.publisher));
    let mut drain = writes.into_iter().peekable();
    while let Some(first) = drain.next() {
        let key = store_key(&first.publisher);
        let mut group = vec![first];
        while drain.peek().is_some_and(|w| store_key(&w.publisher) == key) {
            if let Some(next) = drain.next() {
                group.push(next);
            }
        }
        let mut publishers = Vec::with_capacity(group.len());
        let mut metadata = Vec::with_capacity(group.len());
        for w in group {
            publishers.push(w.publisher);
            metadata.push((w.location, w.hash, w.class, w.stub));
        }
        let stubs: Vec<_> = metadata
            .iter()
            .map(|(location, hash, class, stub)| StubEntry {
                location: *location,
                hash: *hash,
                fqn: class.as_str(),
                stub,
            })
            .collect();
        if let Err(e) = disk_cache::write_class_stubs_with_leases(&stubs, publishers) {
            tracing::debug!("stub cache write error: {e}");
        }
    }
}

/// Commit `indexes`, one transaction per distinct open store instance.
fn commit_indexes(mut indexes: Vec<IndexWrite>) {
    indexes.sort_by_key(|w| store_key(&w.publisher));
    let mut drain = indexes.into_iter().peekable();
    while let Some(first) = drain.next() {
        let key = store_key(&first.publisher);
        let mut group = vec![first];
        while drain.peek().is_some_and(|w| store_key(&w.publisher) == key) {
            if let Some(next) = drain.next() {
                group.push(next);
            }
        }
        let mut publishers = Vec::with_capacity(group.len());
        let mut metadata = Vec::with_capacity(group.len());
        for w in group {
            publishers.push(w.publisher);
            metadata.push((w.location, w.hash, w.release, w.index));
        }
        let entries: Vec<_> = metadata
            .iter()
            .map(|(location, hash, release, index)| ArchiveIndexEntry {
                location: *location,
                hash: *hash,
                release: *release,
                index,
            })
            .collect();
        if let Err(e) = disk_cache::write_archive_indexes_with_leases(&entries, publishers) {
            tracing::debug!("archive index cache write error: {e}");
        }
    }
}

/// Commit `archives`, one transaction per distinct open store instance.
fn commit_archives(mut archives: Vec<ArchiveWrite>) {
    archives.sort_by_key(|w| store_key(&w.publisher));
    let mut drain = archives.into_iter().peekable();
    while let Some(first) = drain.next() {
        let key = store_key(&first.publisher);
        let mut group = vec![first];
        while drain.peek().is_some_and(|w| store_key(&w.publisher) == key) {
            if let Some(next) = drain.next() {
                group.push(next);
            }
        }
        let mut publishers = Vec::with_capacity(group.len());
        let mut metadata = Vec::with_capacity(group.len());
        for w in group {
            publishers.push(w.publisher);
            metadata.push((w.location, w.hash, w.release, w.source_set, w.value));
        }
        let entries: Vec<_> = metadata
            .iter()
            .map(
                |(location, hash, release, source_set, value)| ArchiveEntry {
                    location: *location,
                    hash: *hash,
                    release: *release,
                    source_set: source_set.as_deref(),
                    value,
                },
            )
            .collect();
        if let Err(e) = write_archive_values_with_leases(&entries, publishers) {
            tracing::debug!("archive value cache write error: {e}");
        }
    }
}
