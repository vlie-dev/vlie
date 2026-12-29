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

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use smol_str::SmolStr;

use crate::class_stub::ClassStub;
use crate::disk_cache;
use crate::jar::JarClassIndex;
use crate::jdk_modules::ModuleDescriptor;
use crate::symbol_cache::{ArchiveEntry, ArchiveValue, write_archive_values, write_kotlin_classes};

/// The most stubs one write transaction commits, so a reader of another
/// process never waits behind one long transaction.
const BATCH: usize = 1024;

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
    /// Whether the archive with this content has Kotlin classes.
    KotlinClasses([u8; 16], bool),
    JdkModules(JdkModulesWrite),
    Index(IndexWrite),
    /// Answer once every write queued before it is committed.
    Flush(Sender<()>),
}

/// The writer thread's queue, or `None` when the thread didn't start.
fn writer() -> Option<&'static Sender<Message>> {
    static WRITER: OnceLock<Option<Sender<Message>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (send, receive) = mpsc::channel();
            match std::thread::Builder::new()
                .name("vlie-stub-cache".to_owned())
                .spawn(move || run(&receive))
            {
                Ok(_) => Some(send),
                Err(e) => {
                    tracing::debug!("the stub cache writer didn't start: {e}");
                    None
                }
            }
        })
        .as_ref()
}

/// Queue `stub` for the cache under `dir`.
pub(crate) fn queue(hash: [u8; 16], class: &str, stub: Arc<ClassStub>, dir: Arc<Path>) {
    if let Some(writer) = writer() {
        let _ = writer.send(Message::Write(Write {
            hash,
            class: SmolStr::from(class),
            stub,
            dir,
        }));
    }
}

/// Queue `descriptors`, a JDK's decoded module descriptors with
/// `fingerprint`, for the cache under `dir`.
pub(crate) fn queue_jdk_modules(
    fingerprint: u64,
    descriptors: Arc<[ModuleDescriptor]>,
    dir: Arc<Path>,
) {
    if let Some(writer) = writer() {
        let _ = writer.send(Message::JdkModules(JdkModulesWrite {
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
        let _ = writer.send(Message::Index(IndexWrite {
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
        let _ = writer.send(Message::Archive(ArchiveWrite {
            hash,
            release,
            source_set,
            value,
        }));
    }
}

/// Queue whether the archive hashed `hash` has a class with Kotlin metadata
/// for the shared user cache.
pub(crate) fn queue_kotlin_classes(hash: [u8; 16], found: bool) {
    if let Some(writer) = writer() {
        let _ = writer.send(Message::KotlinClasses(hash, found));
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
    let Some(writer) = writer() else {
        return;
    };
    let (done, wait) = mpsc::channel();
    if writer.send(Message::Flush(done)).is_err() {
        return;
    }
    match limit {
        Some(limit) => {
            let _ = wait.recv_timeout(limit);
        }
        None => {
            let _ = wait.recv();
        }
    }
}

/// The writer thread: take every message that waits, commit the writes in
/// batches, then answer the flushes among them.
fn run(receive: &Receiver<Message>) {
    while let Ok(first) = receive.recv() {
        let mut writes = Vec::new();
        let mut descriptor_writes = Vec::new();
        let mut indexes = Vec::new();
        let mut archives = Vec::new();
        let mut kotlin_classes = Vec::new();
        let mut flushes = Vec::new();
        let mut next = Some(first);
        while let Some(message) = next {
            match message {
                Message::Write(write) => writes.push(write),
                Message::JdkModules(write) => descriptor_writes.push(write),
                Message::Index(index) => indexes.push(index),
                Message::Archive(write) => archives.push(write),
                Message::KotlinClasses(hash, found) => kotlin_classes.push((hash, found)),
                Message::Flush(done) => flushes.push(done),
            }
            let taken = writes.len() + indexes.len() + archives.len() + kotlin_classes.len();
            next = if taken < BATCH {
                receive.try_recv().ok()
            } else {
                None
            };
        }
        commit(writes);
        commit_indexes(&indexes);
        commit_archives(&archives);
        if !kotlin_classes.is_empty()
            && let Err(e) = write_kotlin_classes(&kotlin_classes)
        {
            tracing::debug!("Kotlin class answer cache write error: {e}");
        }
        for write in descriptor_writes {
            if let Err(e) = disk_cache::write_jdk_module_descriptors(
                write.fingerprint,
                &write.descriptors,
                &write.dir,
            ) {
                tracing::debug!("JDK module descriptor cache write error: {e}");
            }
        }
        for done in flushes {
            let _ = done.send(());
        }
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

    /// REQ-3114: a queued stub reaches the cache once the writer flushes.
    /// The test waits for the flush itself, because the exit-time deadline
    /// of [`flush_stub_cache`] can pass first on a loaded machine.
    #[test]
    fn a_queued_stub_is_on_disk_after_a_flush() {
        let dir = tempfile::tempdir().unwrap();
        let stub = Arc::new(ClassStub::new(SmolStr::from("q.Queued")));
        queue([7; 16], "q.Queued", stub.clone(), Arc::from(dir.path()));
        flush(None);
        let read = disk_cache::read_class_stub_from_cache([7; 16], "q.Queued", dir.path());
        assert_eq!(read.unwrap().as_ref(), Some(&*stub));
    }
}
