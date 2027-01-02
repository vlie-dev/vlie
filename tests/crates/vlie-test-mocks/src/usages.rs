// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A main loop on a thread of its own, an in-memory [`UsageStore`] substitute,
//! and coverage helpers for usage write-back tests.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use async_lsp::router::Router;
use futures::channel::oneshot;
use futures::future::select;
use futures::stream::TryStreamExt as _;
use parking_lot::{Condvar, Mutex};
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language};
use vlie_item_tree::persist::{CheckoutStore, StoreEntry, StoredIndex, relative_path_below};
use vlie_lsp_execution::{Lease, Resume, SnapshotAccess, SnapshotRequest, Snapshots};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::transport::Session;
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion};
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_usage_collection::{
    Collector, EncodedBatch, EncodedEntry, IndexWrite, ProbedBatch, StorePresence, UsageStore,
};
use vlie_salsa::{
    CompilationId, Durability, Persisted, PersistedReader, SourceFile, VfsChange, VlieDatabase,
    Workspace, apply_vfs_changes,
};
use vlie_store::{Checkout, CheckoutId, FileReference, Keying, StoreError, Table};
use vlie_vfs::{FileLanguage, Vfs};

/// A main loop that answers events on a thread of its own until this drops.
/// Its client sends nothing and reads everything.
pub struct Serving {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Serving {
    /// Serve `router`, which the returned client reaches.
    pub fn start<St: Send + 'static>(router: Router<St>) -> (Client, Self) {
        let (session, client) = Session::new(|_| router);
        let (stop, stopped) = oneshot::channel();
        let thread = std::thread::spawn(move || {
            let silent = futures::stream::pending::<std::io::Result<Vec<u8>>>();
            let served = session.run(silent.into_async_read(), futures::io::sink());
            futures::executor::block_on(select(Box::pin(served), stopped));
        });
        let serving = Self {
            stop: Some(stop),
            thread: Some(thread),
        };
        (client, serving)
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking(), "the main loop");
        }
    }
}

fn reading_tag(language: Language, path: &str) -> u8 {
    match language {
        Language::Unknown => 0,
        Language::Java if vlie_parse_queries::is_java_module_info_path(path) => 1,
        Language::Java => 2,
        Language::Kotlin => 3,
        Language::KotlinScript => 4,
        Language::Groovy => 5,
        Language::Scala => 6,
        Language::Clojure => 7,
    }
}

fn identity_below(worktree: &str, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
    let compilation =
        compilation.map(|id| (relative_path_below(worktree, &id.module), id.name.as_str()));
    vlie_store::path_identity(compilation, relative_path_below(worktree, path))
}

fn entry_key(worktree: &str, entry: &StoreEntry, table: Table) -> Vec<u8> {
    match table.keying() {
        Keying::Content => vlie_store::content_key(
            entry.content_hash.as_bytes(),
            reading_tag(entry.language, &entry.path),
        )
        .to_vec(),
        Keying::Path | Keying::Other => {
            let id = identity_below(worktree, &entry.path, entry.compilation.as_ref());
            vlie_store::path_key(&id, entry.content_hash.as_bytes()).to_vec()
        }
    }
}

fn file_reference(worktree: &str, entry: &StoreEntry) -> FileReference {
    FileReference {
        identity: identity_below(worktree, &entry.path, entry.compilation.as_ref()),
        content: *entry.content_hash.as_bytes(),
    }
}

fn wants(mask: u16, index: &dyn StoredIndex) -> bool {
    !index.content_only() || mask & index.table().bit() == 0
}

type KeyRefMap = FxHashMap<(Table, Vec<u8>), ([u8; 16], Option<[u8; 16]>)>;

#[derive(Default)]
struct StoreData {
    tables: FxHashMap<(Table, Vec<u8>), Vec<u8>>,
    /// Map each `(table, key)` to the content/path reference that keeps it live.
    key_refs: KeyRefMap,
    held: FxHashSet<FileReference>,
}

#[derive(Default)]
struct GateState {
    paused: bool,
    entered: u64,
}

struct WriteGate {
    state: Mutex<GateState>,
    condvar: Condvar,
}

impl Default for WriteGate {
    fn default() -> Self {
        Self {
            state: Mutex::new(GateState::default()),
            condvar: Condvar::new(),
        }
    }
}

impl WriteGate {
    fn wait_while_paused(&self) {
        let mut state = self.state.lock();
        if state.paused {
            state.entered += 1;
            self.condvar.notify_all();
        }
        while state.paused {
            self.condvar.wait(&mut state);
        }
    }
}

/// Guard holding writes on a [`MockUsageStore`] paused until dropped.
pub struct MockStoreHold {
    gate: Arc<WriteGate>,
    initial_entered: u64,
}

impl MockStoreHold {
    /// Block until at least one `write_batch` call has entered the held gate
    /// since this guard was created, or return `false` if `timeout` elapses.
    pub fn wait_until_entered(&self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.gate.state.lock();
        while state.entered == self.initial_entered {
            if self
                .gate
                .condvar
                .wait_until(&mut state, deadline)
                .timed_out()
            {
                return state.entered > self.initial_entered;
            }
        }
        true
    }
}

impl Drop for MockStoreHold {
    fn drop(&mut self) {
        self.gate.state.lock().paused = false;
        self.gate.condvar.notify_all();
    }
}

struct MockStoreReader {
    worktree: SmolStr,
    data: Arc<Mutex<StoreData>>,
    corrupt: Arc<AtomicBool>,
}

impl PersistedReader for MockStoreReader {
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        if self.corrupt.load(Ordering::Acquire) {
            return false;
        }
        let Some(table) = Table::from_name(table) else {
            return false;
        };
        let bytes = self.data.lock().tables.get(&(table, key.to_vec())).cloned();
        let Some(bytes) = bytes else {
            return false;
        };
        if !f(&bytes) {
            self.corrupt.store(true, Ordering::Release);
            return false;
        }
        true
    }

    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        identity_below(&self.worktree, path, compilation)
    }

    fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Acquire)
    }
}

/// Purely in-memory [`UsageStore`] substitute supporting deterministic write
/// holds, corruption injection, reclamation, and real [`PersistedReader`]
/// handle attachment without LMDB or filesystem I/O.
pub struct MockUsageStore {
    worktree: SmolStr,
    checkout_id: CheckoutId,
    data: Arc<Mutex<StoreData>>,
    corrupt: Arc<AtomicBool>,
    gate: Arc<WriteGate>,
    reader: Arc<dyn PersistedReader>,
    release_pages_calls: AtomicUsize,
    reclaim_calls: AtomicUsize,
}

impl MockUsageStore {
    /// Creates an in-memory usage store anchored at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Arc<Self> {
        let root = root.into();
        let worktree = vlie_core::logical_path(&root);
        let checkout_id = Checkout::new(&root).id();
        let data = Arc::new(Mutex::new(StoreData::default()));
        let corrupt = Arc::new(AtomicBool::new(false));
        let reader: Arc<dyn PersistedReader> = Arc::new(MockStoreReader {
            worktree: worktree.clone(),
            data: Arc::clone(&data),
            corrupt: Arc::clone(&corrupt),
        });
        Arc::new(Self {
            worktree,
            checkout_id,
            data,
            corrupt,
            gate: Arc::new(WriteGate::default()),
            reader,
            release_pages_calls: AtomicUsize::new(0),
            reclaim_calls: AtomicUsize::new(0),
        })
    }

    /// Block subsequent `hold` and `write_batch` transactions until the
    /// returned guard drops.
    pub fn hold_writes(&self) -> MockStoreHold {
        let mut state = self.gate.state.lock();
        state.paused = true;
        let initial_entered = state.entered;
        MockStoreHold {
            gate: Arc::clone(&self.gate),
            initial_entered,
        }
    }

    /// Compute the exact storage key for `(entry, table)`.
    pub fn key(&self, entry: &StoreEntry, table: Table) -> Vec<u8> {
        entry_key(&self.worktree, entry, table)
    }

    /// Directly store raw bytes in `table` under `key`.
    pub fn put_raw(&self, table: Table, key: Vec<u8>, bytes: Vec<u8>) {
        self.data.lock().tables.insert((table, key), bytes);
    }

    /// Read raw bytes from `table` under `key`.
    pub fn get_raw(&self, table: Table, key: &[u8]) -> Option<Vec<u8>> {
        self.data.lock().tables.get(&(table, key.to_vec())).cloned()
    }

    /// Remove every entry stored in `table`.
    pub fn clear_table(&self, table: Table) {
        let mut data = self.data.lock();
        data.tables.retain(|(t, _), _| *t != table);
        data.key_refs.retain(|(t, _), _| *t != table);
    }

    /// Mark or clear the store's corrupt state.
    pub fn set_corrupt(&self, corrupt: bool) {
        self.corrupt.store(corrupt, Ordering::Release);
    }

    /// Whether the store has been marked corrupt.
    pub fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Acquire)
    }

    /// Whether `entry` is currently recorded as held by this checkout.
    pub fn is_held(&self, entry: &StoreEntry) -> bool {
        if entry.content_hash.is_unknown() {
            return false;
        }
        let reference = file_reference(&self.worktree, entry);
        self.data.lock().held.contains(&reference)
    }

    /// Bitmask of tables among `indexes` that currently hold a value for `entry`.
    pub fn present_mask(&self, entry: &StoreEntry, indexes: &[&dyn StoredIndex]) -> u16 {
        if entry.content_hash.is_unknown() || self.is_corrupt() {
            return 0;
        }
        let data = self.data.lock();
        let mut mask = 0u16;
        for index in indexes {
            let table = index.table();
            let key = entry_key(&self.worktree, entry, table);
            if data.tables.contains_key(&(table, key)) {
                mask |= table.bit();
            }
        }
        mask
    }

    /// Reclaim entries whose content/identity references are no longer held.
    pub fn reclaim_unheld(&self) {
        let mut data = self.data.lock();
        let held_contents: FxHashSet<[u8; 16]> = data.held.iter().map(|r| r.content).collect();
        let held_pairs: FxHashSet<([u8; 16], [u8; 16])> =
            data.held.iter().map(|r| (r.content, r.identity)).collect();
        let dead: Vec<(Table, Vec<u8>)> = data
            .key_refs
            .iter()
            .filter_map(|(k, &(content, identity))| {
                let alive = match identity {
                    Some(id) => held_pairs.contains(&(content, id)),
                    None => held_contents.contains(&content),
                };
                (!alive).then(|| k.clone())
            })
            .collect();
        for key in dead {
            data.tables.remove(&key);
            data.key_refs.remove(&key);
        }
    }

    /// Number of [`UsageStore::release_pages`] calls received.
    pub fn release_pages_count(&self) -> usize {
        self.release_pages_calls.load(Ordering::Acquire)
    }

    /// Number of [`UsageStore::reclaim_if_due`] calls received.
    pub fn reclaim_if_due_count(&self) -> usize {
        self.reclaim_calls.load(Ordering::Acquire)
    }
}

impl UsageStore for MockUsageStore {
    fn release_pages(&self) {
        self.release_pages_calls.fetch_add(1, Ordering::AcqRel);
    }

    fn hold(&self, entries: &[StoreEntry]) {
        self.gate.wait_while_paused();
        if self.is_corrupt() {
            return;
        }
        let mut data = self.data.lock();
        data.held = entries
            .iter()
            .filter(|entry| !entry.content_hash.is_unknown())
            .map(|entry| file_reference(&self.worktree, entry))
            .collect();
    }

    fn probe_batch(
        &self,
        mut files: Vec<(FileId, StoreEntry)>,
        indexes: &[&dyn StoredIndex],
    ) -> Option<ProbedBatch> {
        files.retain(|(_, entry)| !entry.content_hash.is_unknown());
        let masks: Vec<u16> = files
            .iter()
            .map(|(_, entry)| self.present_mask(entry, indexes))
            .collect();
        let needs_work = masks
            .iter()
            .any(|&mask| indexes.iter().any(|&index| wants(mask, index)));
        needs_work.then_some(ProbedBatch::Custom { files, masks })
    }

    fn encode_batch<'i>(
        &self,
        db: &VlieDatabase,
        batch: &mut ProbedBatch,
        indexes: &[&'i dyn StoredIndex],
    ) -> Result<EncodedBatch<'i>, StoreError> {
        let ProbedBatch::Custom { files, masks } = batch else {
            return Ok(EncodedBatch::Custom {
                entries: Vec::new(),
                held: Vec::new(),
            });
        };
        let mut entries = Vec::new();
        let mut held = Vec::new();
        let mut keyed: FxHashSet<(Table, Vec<u8>)> = FxHashSet::default();
        for ((id, entry), &mask) in files.iter().zip(masks.iter()) {
            let Some(file) = db.lookup_file(*id) else {
                continue;
            };
            if StoreEntry::of(db, file) != *entry {
                continue;
            }
            held.push(entry.clone());
            if !indexes.iter().any(|&index| wants(mask, index)) {
                continue;
            }
            for &index in indexes.iter().filter(|&&index| wants(mask, index)) {
                let table = index.table();
                if mask & table.bit() != 0 && index.is_current(db, file, &self.checkout_id) {
                    continue;
                }
                let key = entry_key(&self.worktree, entry, table);
                if !keyed.insert((table, key)) {
                    continue;
                }
                entries.push(EncodedEntry {
                    index,
                    file: *id,
                    table,
                    entry: entry.clone(),
                    bytes: index.encode(db, file)?,
                });
            }
        }
        Ok(EncodedBatch::Custom { entries, held })
    }

    fn write_batch(
        &self,
        _batch: &ProbedBatch,
        encoded: &EncodedBatch<'_>,
    ) -> Result<usize, StoreError> {
        self.gate.wait_while_paused();
        if self.is_corrupt() {
            return Err(StoreError::Corrupt {
                table: Table::Usage.name(),
            });
        }
        let EncodedBatch::Custom { entries, held } = encoded else {
            return Ok(0);
        };
        let mut data = self.data.lock();
        let mut holders = FxHashSet::default();
        holders.insert(self.checkout_id);
        let mut staged = Vec::with_capacity(entries.len());
        for item in entries {
            let key = entry_key(&self.worktree, &item.entry, item.table);
            let value = if item.index.content_only() {
                item.bytes.clone()
            } else {
                let existing = data
                    .tables
                    .get(&(item.table, key.clone()))
                    .map(Vec::as_slice);
                match item
                    .index
                    .merge(existing, &item.bytes, &self.checkout_id, &holders)
                {
                    Ok(merged) => merged,
                    Err(error) => {
                        if matches!(error, StoreError::Corrupt { .. }) {
                            self.corrupt.store(true, Ordering::Release);
                        }
                        return Err(error);
                    }
                }
            };
            let content = *item.entry.content_hash.as_bytes();
            let identity = match item.table.keying() {
                Keying::Content => None,
                Keying::Path | Keying::Other => {
                    Some(file_reference(&self.worktree, &item.entry).identity)
                }
            };
            staged.push((item.table, key, value, content, identity));
        }
        // Commit atomically only after every entry in the batch succeeds.
        for entry in held {
            if !entry.content_hash.is_unknown() {
                data.held.insert(file_reference(&self.worktree, entry));
            }
        }
        for (table, key, value, content, identity) in staged {
            data.tables.insert((table, key.clone()), value);
            data.key_refs.insert((table, key), (content, identity));
        }
        Ok(entries.len())
    }

    fn reclaim_if_due(&self) {
        self.reclaim_calls.fetch_add(1, Ordering::AcqRel);
    }

    fn probe_presence(
        &self,
        entries: &[StoreEntry],
        indexes: &[&dyn StoredIndex],
    ) -> StorePresence {
        let mut map = FxHashMap::default();
        for entry in entries {
            let mask = self.present_mask(entry, indexes);
            if mask != 0 {
                map.insert(entry.clone(), mask);
            }
        }
        StorePresence::Masks(map)
    }

    fn attach(&self, db: &mut VlieDatabase, files: &[SourceFile], presence: &StorePresence) {
        let StorePresence::Masks(masks) = presence else {
            return;
        };
        for &file in files {
            let entry = StoreEntry::of(db, file);
            let Some(&mask) = masks.get(&entry) else {
                continue;
            };
            let tables_mask = match file.persisted(db) {
                Some(existing)
                    if existing.content_hash == entry.content_hash
                        && Arc::ptr_eq(&existing.reader, &self.reader) =>
                {
                    existing.tables_mask | mask
                }
                _ => mask,
            };
            file.set_persisted(db).to(Some(Persisted {
                content_hash: entry.content_hash,
                tables_mask,
                reader: Arc::clone(&self.reader),
            }));
        }
    }
}

fn run_coverage_persist(usages: &Collector, files: &[(FileId, &Path)]) -> VlieDatabase {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);

    let mut db = VlieDatabase::new();
    let changes: Vec<VfsChange> = files
        .iter()
        .map(|&(file, path)| {
            let language = match FileLanguage::from_path(path) {
                FileLanguage::Java => Language::Java,
                FileLanguage::Kotlin => Language::Kotlin,
                other => panic!("no source language: {other:?}"),
            };
            let name = path.file_name().expect("a file name").to_string_lossy();
            let own = path.with_file_name(format!("{}-{name}", file.index()));
            VfsChange::create(
                file,
                format!("// {} in look {call}\n", file.index()).into(),
                language,
                vlie_core::logical_path(&own),
                Durability::LOW,
            )
        })
        .collect();
    apply_vfs_changes(&mut db, &changes);
    let ids: Arc<[FileId]> = files.iter().map(|&(file, _)| file).collect();
    let members = Workspace::new(&db, ids);
    db.set_workspace_handle(members);

    let identity = Arc::new(());
    let mut router = Router::new((db.clone(), SnapshotGuard::default()));
    let own = identity.clone();
    router.event::<SnapshotRequest>(move |(db, guard), request| {
        let version = SnapshotVersion::default();
        request.deliver(&own, SnapshotAccess { db, guard, version });
        std::ops::ControlFlow::Continue(())
    });
    let (client, _serving) = Serving::start(router);
    let resume = Resume::new(
        client,
        identity,
        Reruns::AFTER_INTERNAL,
        SnapshotVersion::default(),
    );
    let mut snapshots = Snapshots::new(db.clone(), &Lease::default().resuming(resume));
    let write = IndexWrite::new(usages, &Vfs::new());
    let written = std::thread::scope(|scope| {
        scope
            .spawn(move || write.persist(&mut snapshots))
            .join()
            .expect("the write-back")
    });
    assert_eq!(written, Some(()), "no change ends the write-back");
    db
}

/// Which of `files`, each with its path, a write-back of `usages` records in
/// each concrete [`CheckoutStore`], in the order of `files`.
pub fn covered(
    usages: &Collector,
    stores: &[Arc<CheckoutStore>],
    files: &[(FileId, &Path)],
) -> Vec<Vec<FileId>> {
    let db = run_coverage_persist(usages, files);
    stores
        .iter()
        .map(|store| {
            files
                .iter()
                .map(|&(file, _)| file)
                .filter(|&file| {
                    let source = db.lookup_file(file).expect("a file of the database");
                    let held = store.references(&[StoreEntry::of(&db, source)]);
                    store.holds_all(store.checkout(), &held).expect("a read")
                })
                .collect()
        })
        .collect()
}

/// Which of `files`, each with its path, a write-back of `usages` records in
/// each in-memory [`MockUsageStore`], in the order of `files`.
pub fn covered_mock(
    usages: &Collector,
    stores: &[Arc<MockUsageStore>],
    files: &[(FileId, &Path)],
) -> Vec<Vec<FileId>> {
    let db = run_coverage_persist(usages, files);
    stores
        .iter()
        .map(|store| {
            files
                .iter()
                .map(|&(file, _)| file)
                .filter(|&file| {
                    let source = db.lookup_file(file).expect("a file of the database");
                    store.is_held(&StoreEntry::of(&db, source))
                })
                .collect()
        })
        .collect()
}

/// Seed an in-memory `VlieDatabase` and `Vfs` with `files` under `root`
/// without touching disk or running workspace bootstrap.
pub fn seed_memory_files(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    root: &Path,
    files: &[(&str, &str)],
) -> Vec<FileId> {
    let mut ids = Vec::with_capacity(files.len());
    let mut changes = Vec::with_capacity(files.len());
    for &(rel, text) in files {
        let path = root.join(rel);
        let file_lang = FileLanguage::from_path(&path);
        let language = match file_lang {
            FileLanguage::Java => Language::Java,
            FileLanguage::Kotlin => Language::Kotlin,
            _ => Language::Unknown,
        };
        let id = vfs.intern_file(&path, file_lang);
        let hash = ContentHash::of(text);
        let _ = hash;
        ids.push(id);
        changes.push(VfsChange::create(
            id,
            text.into(),
            language,
            vlie_core::logical_path(&path),
            Durability::MEDIUM,
        ));
    }
    apply_vfs_changes(db, &changes);
    ids
}
