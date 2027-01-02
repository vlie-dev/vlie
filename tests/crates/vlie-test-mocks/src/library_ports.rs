// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared test substitutes for binary-archive, library-index, and shared-artifact ports.

use std::any::Any;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;
use vlie_binary_archives::jimage::{Stamp, StampSource};
use vlie_core::{ContentHash, FileStamp};
use vlie_library_index::prefetch::{PrefetchExecutor, PrefetchWorkerHandle};
use vlie_library_index::queries::{ClasspathIo, OsClasspathIo};
use vlie_salsa::SharedArtifacts;

/// [`StampSource`] that initially reports the OS reliable stamp, then shifts
/// the reported modification time once [`Self::bump`] is called.
#[derive(Debug, Default)]
pub struct ScriptedStampSource {
    shift_secs: AtomicU64,
    calls: AtomicUsize,
}

impl ScriptedStampSource {
    /// Creates a stamp source starting with zero shift.
    pub const fn new() -> Self {
        Self {
            shift_secs: AtomicU64::new(0),
            calls: AtomicUsize::new(0),
        }
    }

    /// Shifts subsequent observed modification times by `secs` seconds.
    pub fn bump(&self, secs: u64) {
        self.shift_secs.fetch_add(secs, Ordering::AcqRel);
    }

    /// Number of [`StampSource::stamp`] calls observed.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl StampSource for ScriptedStampSource {
    fn stamp(&self, meta: &std::fs::Metadata) -> Stamp {
        self.calls.fetch_add(1, Ordering::AcqRel);
        let shift = self.shift_secs.load(Ordering::Acquire);
        let modified = meta.modified().ok().map(|t| t + Duration::from_secs(shift));
        (meta.len(), modified, FileStamp::of(meta))
    }
}

/// Counting [`ClasspathIo`] proxy delegating to [`OsClasspathIo`].
#[derive(Default)]
pub struct CountingClasspathIo {
    snapshot_calls: AtomicUsize,
    hash_calls: AtomicUsize,
}

impl CountingClasspathIo {
    /// Creates a zeroed counting classpath I/O port.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of `class_directory_snapshot` calls observed.
    pub fn snapshot_calls(&self) -> usize {
        self.snapshot_calls.load(Ordering::Acquire)
    }

    /// Number of `hash_open_archive` calls observed.
    pub fn hash_calls(&self) -> usize {
        self.hash_calls.load(Ordering::Acquire)
    }
}

impl ClasspathIo for CountingClasspathIo {
    fn class_directory_snapshot(
        &self,
        path: &Path,
    ) -> std::io::Result<(ContentHash, Vec<(String, ContentHash)>)> {
        self.snapshot_calls.fetch_add(1, Ordering::AcqRel);
        OsClasspathIo.class_directory_snapshot(path)
    }

    fn hash_open_archive(&self, file: &mut File) -> std::io::Result<ContentHash> {
        self.hash_calls.fetch_add(1, Ordering::AcqRel);
        OsClasspathIo.hash_open_archive(file)
    }
}

struct ControlledHandle {
    finished: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl PrefetchWorkerHandle for ControlledHandle {
    fn is_finished(&mut self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    fn join(mut self: Box<Self>) {
        if let Some(handle) = self.join_handle.take() {
            drop(handle.join());
        }
        self.finished.store(true, Ordering::Release);
    }
}

/// [`PrefetchExecutor`] that runs each worker closure to completion on a
/// thread while holding `is_finished() == false` until explicitly released,
/// allowing tests to deterministically hold a vacated seat before handle completion.
#[derive(Default)]
pub struct ControlledPrefetchExecutor {
    seats: Mutex<Vec<usize>>,
    flags: Mutex<Vec<Arc<AtomicBool>>>,
    vacated: Mutex<Vec<Arc<AtomicBool>>>,
}

impl ControlledPrefetchExecutor {
    /// Creates an empty controlled executor.
    pub fn new() -> Self {
        Self::default()
    }

    /// Seat indices passed to [`PrefetchExecutor::spawn`] in spawn order.
    pub fn spawned_seats(&self) -> Vec<usize> {
        self.seats.lock().clone()
    }

    /// Waits until worker `index` has finished its closure (vacated its seat)
    /// while keeping its handle marked unfinished.
    pub fn wait_until_vacated(&self, index: usize) {
        let flag = Arc::clone(&self.vacated.lock()[index]);
        while !flag.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
    }

    /// Marks worker `index`'s handle as finished so `Prefetch::replace` can prune it.
    pub fn mark_finished(&self, index: usize) {
        self.flags.lock()[index].store(true, Ordering::Release);
    }
}

impl PrefetchExecutor for ControlledPrefetchExecutor {
    fn spawn(
        &self,
        seat: usize,
        task: Box<dyn FnOnce() + Send>,
    ) -> Option<Box<dyn PrefetchWorkerHandle>> {
        let finished = Arc::new(AtomicBool::new(false));
        let vacated = Arc::new(AtomicBool::new(false));
        let vacated_worker = Arc::clone(&vacated);
        let join_handle = std::thread::Builder::new()
            .name(format!("vlie-mock-prefetch-{seat}"))
            .spawn(move || {
                task();
                vacated_worker.store(true, Ordering::Release);
            })
            .ok()?;
        self.seats.lock().push(seat);
        self.flags.lock().push(Arc::clone(&finished));
        self.vacated.lock().push(vacated);
        Some(Box::new(ControlledHandle {
            finished,
            join_handle: Some(join_handle),
        }))
    }
}

/// In-memory [`SharedArtifacts`] substitute for testing shared-content isolation.
#[derive(Default)]
pub struct MemorySharedArtifacts {
    item_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    module_item_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
}

impl SharedArtifacts for MemorySharedArtifacts {
    fn item_tree(&self, module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        let slot = if module_info {
            &self.module_item_tree
        } else {
            &self.item_tree
        };
        slot.get().map(Arc::clone)
    }

    fn set_item_tree(&self, module_info: bool, tree: Arc<dyn Any + Send + Sync>) {
        let slot = if module_info {
            &self.module_item_tree
        } else {
            &self.item_tree
        };
        drop(slot.set(tree));
    }

    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.word_filter.get().map(Arc::clone)
    }

    fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
        drop(self.word_filter.set(filter));
    }
}
