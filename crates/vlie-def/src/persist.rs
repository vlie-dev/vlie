// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-file indexes in the persistent store (ADR-0434, ADR-0452).
//!
//! Every per-file index has one lifecycle. On start, each file whose content
//! hash has entries in the workspace store gets them as its persisted
//! input, one value per table, so its indexes are read, not computed
//! (REQ-9895). After analysis, every value the store lacked is written back
//! in one write transaction (REQ-9909). The store holds query inputs only,
//! never a result of the graph itself (REQ-1041).
//!
//! A stored value is used only while the file's content hash matches the
//! one it was stored under (REQ-8304). Each table's version also names the
//! build that wrote it, because an index depends on the code that computes
//! it, and a value written by another build could differ from the one this
//! build computes.
//!
//! The worktrees of one repository share the store (REQ-6223). A value that
//! follows from a file's text alone is stored once for every file with that
//! text, and one that depends on where the file is or what compiles it is
//! stored under its path in the worktree. [`CheckoutStore`] names files that
//! way and records which content each worktree holds.
//!
//! An index states what it computes by implementing [`PerFileIndex`], and
//! [`load`], [`stored`] and [`persist`] do the rest, so no index carries
//! persistence code of its own.

use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;

use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::rancor::Error;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use rkyv::{Archive, Archived, Deserialize, Serialize};
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter;
use vlie_salsa::{Db, Persisted, PersistedReader, SourceFile};
use vlie_store::{
    Checkout, CheckoutId, FileReference, Keying, RetireClaims, Store, StoreError, Table,
};

use crate::ItemTree;

mod checkout;
mod workspace;

pub use checkout::{CheckoutStore, StoreEntry};
use checkout::{canonical, entry_key, reading};
pub use workspace::{
    workspace_store_dir, workspace_store_dir_for_toolchain, workspace_store_dir_in,
};

/// One index computed from one file and stored under its content hash, with
/// the file's place in the worktree where its table is keyed by path.
pub trait PerFileIndex: 'static {
    /// The table its values are stored in.
    const TABLE: Table;
    /// The value format, apart from the build that wrote it; bump it when
    /// `Value` changes shape.
    const FORMAT_VERSION: u32;
    /// The stored value.
    type Value: Archive<
            Archived: for<'a> rkyv::bytecheck::CheckBytes<HighValidator<'a, Error>>
                          + Deserialize<Self::Value, HighDeserializer<Error>>,
        > + for<'a> Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, Error>>
        + Send
        + Sync
        + 'static;

    /// The file's current value, which the index's tracked query returns.
    fn current(db: &dyn Db, file: SourceFile) -> Arc<Self::Value>;

    /// Adapt a stored value to `file`: give it what the stored form leaves out
    /// or holds for another process, such as the file id, since ids are
    /// assigned per process, and in a table keyed by content what follows
    /// from the file's path.
    fn adopt(_value: &mut Self::Value, _db: &dyn Db, _file: SourceFile) {}

    /// Whether [`Self::is_current`] depends on workspace state beyond the
    /// file's own content hash (such as the fingerprint of the declarations
    /// it reaches) and therefore must check the stored value before
    /// [`persist`] can skip writing it.
    const NEEDS_CURRENT_CHECK: bool = false;

    /// Whether a stored value still answers for the database as it is, for a
    /// value that depends on more than its file's content, such as a usage
    /// list resolved under other files' declarations, and is recorded as the
    /// one `checkout` reads. [`persist`] writes the current value for a stored
    /// one that isn't.
    fn is_current(_db: &dyn Db, _file: SourceFile, _checkout: &CheckoutId) -> bool {
        true
    }

    /// What to store when `checkout` writes `current` where `stored` is, for
    /// an index with [`Self::NEEDS_CURRENT_CHECK`]. Worktrees that hold one
    /// text of a file in different workspaces need different values, so the
    /// result keeps what each of the other `holders`, the checkouts that hold
    /// that text of the file now, reads.
    fn merge(
        _stored: Option<Self::Value>,
        current: Self::Value,
        _checkout: &CheckoutId,
        _holders: &FxHashSet<CheckoutId>,
    ) -> Self::Value {
        current
    }

    /// `stored` without what only checkouts outside `holders` read, for an
    /// index with [`Self::NEEDS_CURRENT_CHECK`], or `None` when that is all
    /// of it.
    fn retire(stored: Self::Value, _holders: &FxHashSet<CheckoutId>) -> Option<Self::Value> {
        Some(stored)
    }
}

/// The stored value of index `I` for `file`, decoded lazily from the workspace
/// store while the file's content hash matches the one it was stored under.
pub fn stored<I: PerFileIndex>(db: &dyn Db, file: SourceFile) -> Option<Arc<I::Value>> {
    let mut value =
        with_archived::<I, _>(db, file, |v| rkyv::deserialize::<I::Value, Error>(v).ok())??;
    I::adopt(&mut value, db, file);
    Some(Arc::new(value))
}

/// Read an index in place. The callback must finish before calling Salsa.
pub fn with_archived<I: PerFileIndex, R>(
    db: &dyn Db,
    file: SourceFile,
    f: impl FnOnce(&Archived<I::Value>) -> R,
) -> Option<R> {
    let persisted = file.persisted(db);
    let hash = file.content_hash(db);
    let persisted = persisted?;
    if hash.is_unknown() || persisted.content_hash != hash || !persisted.has_table(I::TABLE.bit()) {
        return None;
    }
    let path = file.path(db);
    let key = entry_key(I::TABLE, &hash, reading(file.language(db), path), || {
        let compilation = file_compilation(db, file);
        persisted.reader.identity(path, compilation.as_ref())
    });
    let mut result = None;
    let mut callback = Some(f);
    let valid = persisted
        .reader
        .read_bytes(I::TABLE.name(), &key, &mut |bytes| {
            let Ok(value) = rkyv::access::<Archived<I::Value>, Error>(bytes) else {
                return false;
            };
            result = callback.take().map(|f| f(value));
            true
        });
    // The transaction's final extent check can still reject the mapping
    // after the callback has produced an owned value.
    if valid { result } else { None }
}

/// The compilation `file` belongs to, which the values that depend on what
/// compiles it are stored under.
fn file_compilation(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::CompilationId> {
    db.file_compilations()?.compilation_of(db, file.file_id(db))
}

/// An index with its value type erased, so one call loads or writes several
/// indexes together.
pub trait StoredIndex: Sync {
    /// The table its values are stored in.
    fn table(&self) -> Table;
    /// Whether a matching content hash is sufficient for reuse.
    fn content_only(&self) -> bool;
    /// The table version: the index's format and the build that wrote it.
    fn version(&self) -> u32;
    /// Encode the file's current value.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Encoding`] for a value that has no encoding.
    fn encode(&self, db: &dyn Db, file: SourceFile) -> Result<Vec<u8>, StoreError>;
    /// Whether the stored value passes its additional validity check for
    /// `checkout`.
    fn is_current(&self, db: &dyn Db, file: SourceFile, checkout: &CheckoutId) -> bool;
    /// Join an encoded current value with the encoded one stored, as
    /// [`PerFileIndex::merge`] does.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Corrupt`] when the stored value is no valid
    /// archive, and [`StoreError::Encoding`] when the result has no encoding.
    fn merge(
        &self,
        stored: Option<&[u8]>,
        current: &[u8],
        checkout: &CheckoutId,
        holders: &FxHashSet<CheckoutId>,
    ) -> Result<Vec<u8>, StoreError>;
    /// How the store's reclaim pass drops what no checkout reads from a
    /// stored value, for an index that records who does.
    fn retire(&self) -> Option<RetireClaims>;
}

struct Erased<I>(PhantomData<fn() -> I>);

impl<I: PerFileIndex> StoredIndex for Erased<I> {
    fn content_only(&self) -> bool {
        !I::NEEDS_CURRENT_CHECK
    }
    fn table(&self) -> Table {
        I::TABLE
    }

    fn version(&self) -> u32 {
        build_version(I::FORMAT_VERSION)
    }

    fn encode(&self, db: &dyn Db, file: SourceFile) -> Result<Vec<u8>, StoreError> {
        encoded::<I>(&I::current(db, file))
    }

    fn is_current(&self, db: &dyn Db, file: SourceFile, checkout: &CheckoutId) -> bool {
        I::is_current(db, file, checkout)
    }

    fn merge(
        &self,
        stored: Option<&[u8]>,
        current: &[u8],
        checkout: &CheckoutId,
        holders: &FxHashSet<CheckoutId>,
    ) -> Result<Vec<u8>, StoreError> {
        let stored = stored.map(decode_stored::<I>).transpose()?;
        let current =
            decoded::<I>(current).map_err(|error| StoreError::Encoding(error.to_string()))?;
        encoded::<I>(&I::merge(stored, current, checkout, holders))
    }

    fn retire(&self) -> Option<RetireClaims> {
        I::NEEDS_CURRENT_CHECK.then_some(retire_claims::<I>)
    }
}

/// [`PerFileIndex::retire`] on an encoded value.
fn retire_claims<I: PerFileIndex>(
    stored: &[u8],
    holders: &FxHashSet<CheckoutId>,
) -> Result<Option<Vec<u8>>, StoreError> {
    I::retire(decode_stored::<I>(stored)?, holders)
        .map(|left| encoded::<I>(&left))
        .transpose()
}

fn encoded<I: PerFileIndex>(value: &I::Value) -> Result<Vec<u8>, StoreError> {
    rkyv::to_bytes::<Error>(value)
        .map(|bytes| bytes.into_vec())
        .map_err(|error| StoreError::Encoding(error.to_string()))
}

fn decoded<I: PerFileIndex>(bytes: &[u8]) -> Result<I::Value, Error> {
    let mut aligned = AlignedVec::<16>::with_capacity(bytes.len());
    aligned.extend_from_slice(bytes);
    rkyv::from_bytes::<I::Value, Error>(&aligned)
}

/// Decode a value read from the store, where an invalid archive means the
/// store is corrupt.
fn decode_stored<I: PerFileIndex>(bytes: &[u8]) -> Result<I::Value, StoreError> {
    decoded::<I>(bytes).map_err(|_| StoreError::Corrupt {
        table: I::TABLE.name(),
    })
}

/// Index `I` with its value type erased.
pub fn erased<I: PerFileIndex>() -> &'static dyn StoredIndex {
    &Erased::<I>(PhantomData)
}

/// The item tree as a per-file index.
pub struct ItemTreeIndex;

impl PerFileIndex for ItemTreeIndex {
    const TABLE: Table = Table::ItemTree;
    /// 2: `Annotation` gained `use_site` and `AnnotationArgument` gained
    /// `string_value` (ADR-0439). 3: `MemberItem::Initializer` (ADR-0389).
    /// 4: `EnumConstantItem` gained `has_body`. 5: an implicitly sealed enum
    /// lists its compilation unit's subclasses in `permits`. 6: `TypeParam`
    /// gained `annotations`. 7: a field's and a method's type carry the
    /// array dimensions written after the name. 8: the layout of 7, past the
    /// 7 another line of work used, so neither decodes the other's trees.
    /// 9: a record's implicit accessors are public, and a varargs or C-style
    /// array parameter's declaration nullness sits on the array. 10:
    /// `ClassItem` gained `deprecated_by_doc`. 11: `Modifiers` gained
    /// `DEPRECATED_BY_DOC`, which replaces `ClassItem`'s field, and
    /// `EnumConstantItem` gained `deprecated_by_doc`. 12: `FieldItem` gained
    /// `has_initializer`, and a Java annotation argument records its enum
    /// constant and string literal (ADR-0686). 13: a Java annotation
    /// argument records its class literal and its array elements (ADR-0687).
    /// 15: the tree holds no source offset: an import, an annotation
    /// argument and an enum constant's arguments lose their ranges, and a
    /// function or parameter records only whether it writes a body or a
    /// default.
    /// 16: persist a checked rkyv archive for mapped reads.
    /// 17: preserve structured Kotlin type-use annotations and accessors.
    /// 18: a Java type keeps its type-use annotations, and an annotated type
    /// records which class of a qualified name they stand on.
    /// 19: a Kotlin property keeps its explicit backing field.
    /// 20: preserve array nullability on type references.
    /// 21: a Kotlin accessor keeps its written return type.
    /// 22: the class of a compact compilation unit has no name, since every
    /// file with one text shares the tree.
    const FORMAT_VERSION: u32 = 22;
    type Value = ItemTree;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
        let tree = crate::queries::unversioned_item_tree(db, file);
        if crate::compact_unit::declares_implicit_class(tree) {
            return Arc::new(crate::compact_unit::path_free_item_tree(db, file));
        }
        tree.clone()
    }

    fn adopt(tree: &mut ItemTree, db: &dyn Db, file: SourceFile) {
        tree.file = file.file_id(db);
        crate::compact_unit::name_implicit_class(tree, file.path(db));
    }
}

/// Names needed to build the workspace type index without loading item trees.
pub struct TypeIndexPersist;

impl PerFileIndex for TypeIndexPersist {
    const TABLE: Table = Table::TypeIndex;
    const FORMAT_VERSION: u32 = 1;
    type Value = crate::FileTypes;
    fn current(db: &dyn Db, file: SourceFile) -> Arc<Self::Value> {
        Arc::new(crate::FileTypes::collect(db, file))
    }
}

/// Open the store of the workspace's repository group, salted by model and
/// toolchain, in the user's cache.
///
/// The tables of `indexes` are brought to this build, or `None` is returned
/// when the store cannot be opened.
pub fn open_workspace_store(
    project_root: &Path,
    indexes: &[&dyn StoredIndex],
) -> Option<Arc<CheckoutStore>> {
    open_workspace_store_in(project_root, &vlie_common::user_cache_dir(), indexes)
}

/// The workspace store at `project_root` under `cache`, with the tables of `indexes`
/// brought to this build, or `None` when it can't be opened.
///
/// A store that can't be opened costs the warm start and nothing else, so
/// the failure is logged and analysis goes on without it.
pub fn open_workspace_store_in(
    project_root: &Path,
    cache: &Path,
    indexes: &[&dyn StoredIndex],
) -> Option<Arc<CheckoutStore>> {
    open_workspace_store_for_model_in(
        project_root,
        cache,
        vlie_project::load_workspace_model_fingerprint(project_root),
        indexes,
    )
}

/// Open the workspace store under an explicit Vlie cache base, using the
/// model captured during discovery.
pub fn open_workspace_store_for_model_in(
    project_root: &Path,
    cache: &Path,
    model: u64,
    indexes: &[&dyn StoredIndex],
) -> Option<Arc<CheckoutStore>> {
    let jdk = vlie_stubs::detect_jdk();
    let stdlib = vlie_stubs::detect_kotlin_stdlib();
    let directory =
        workspace::directory_for_model(project_root, cache, model, jdk.path(), stdlib.as_deref());
    let checkout = Checkout::new(&canonical(project_root));
    let opened = Store::shared_retained(&directory, &checkout).and_then(|store| {
        Store::remove_legacy_workspace_store(project_root);
        Store::remove_project_keyed_stores(cache, project_root, vlie_store::UNREFERENCED_RETENTION);
        for index in indexes {
            store.use_table_version(index.table(), index.version())?;
            if let Some(retire) = index.retire() {
                store.retire_claims_with(index.table(), retire);
            }
        }
        Ok(store)
    });
    match opened {
        Ok(store) => Some(CheckoutStore::new(store, project_root)),
        Err(e) => {
            tracing::warn!("workspace store unavailable: {e}");
            None
        }
    }
}

/// `format` combined with the running executable's size and modification
/// time, so any rebuild invalidates the stored values.
fn build_version(format: u32) -> u32 {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            (meta.len(), mtime)
        })
        .unwrap_or_default();
    let mut bytes = Vec::with_capacity(28);
    bytes.extend_from_slice(&format.to_le_bytes());
    bytes.extend_from_slice(&exe.0.to_le_bytes());
    bytes.extend_from_slice(&exe.1.to_le_bytes());
    // The low 32 bits of a 64-bit hash are enough to tell builds apart.
    xxhash_rust::xxh3::xxh3_64(&bytes) as u32
}

/// Attach lazy memory-mapped store handles to each of `files` whose current
/// content has at least one entry among `indexes` in `store`, probing all
/// files in one LMDB read transaction without deserializing any payload.
/// Returns how many files had at least one matching entry.
///
/// This is [`probe`] then [`attach`]; a caller that must not wait on the
/// store where it holds the database probes elsewhere and attaches here.
pub fn load(
    db: &mut dyn Db,
    store: &Arc<CheckoutStore>,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> usize {
    let probed = probe(db, store, files, indexes);
    attach(db, store, files, &probed)
}

/// Which of a set of indexes a store holds for each file it was asked
/// about, as the [`Table::bit`] mask of every table with an entry.
#[derive(Clone, Debug, Default)]
pub struct Presence(FxHashMap<StoreEntry, u16>);

impl Presence {
    /// Whether the probe found a usable handle different from the file's current one.
    pub fn needs_attach(&self, db: &dyn Db, file: SourceFile) -> bool {
        let entry = StoreEntry::of(db, file);
        self.0.get(&entry).is_some_and(|&mask| {
            !file.persisted(db).is_some_and(|handle| {
                handle.content_hash == entry.content_hash
                    && handle.tables_mask == mask
                    && !handle.reader.is_corrupt()
            })
        })
    }
}

/// Which tables of `indexes` hold a value for each of `entries`, probed in
/// one read transaction per key layout, without decoding any value.
pub fn present_masks(
    store: &CheckoutStore,
    entries: &[StoreEntry],
    indexes: &[&dyn StoredIndex],
) -> Vec<u16> {
    let mut masks = vec![0u16; entries.len()];
    for keying in [Keying::Content, Keying::Path] {
        let tables: Vec<Table> = indexes
            .iter()
            .map(|index| index.table())
            .filter(|table| table.keying() == keying)
            .collect();
        let Some(&first) = tables.first() else {
            continue;
        };
        // Every table of one layout keys a file alike.
        let keys: Vec<Vec<u8>> = entries
            .iter()
            .map(|entry| store.key(entry, first))
            .collect();
        for (mask, found) in masks.iter_mut().zip(store.present_masks(&keys, &tables)) {
            *mask |= found;
        }
    }
    masks
}

/// Probe `store` for `entries`, touching no database, so a worker can probe
/// before the files' inputs exist. Entries of unknown content are skipped.
pub fn probe_paths(
    store: &CheckoutStore,
    entries: &[StoreEntry],
    indexes: &[&dyn StoredIndex],
) -> Presence {
    let entries: Vec<StoreEntry> = entries
        .iter()
        .filter(|entry| !entry.content_hash.is_unknown())
        .cloned()
        .collect();
    let masks = present_masks(store, &entries, indexes);
    Presence(
        entries
            .into_iter()
            .zip(masks)
            .filter(|(_, mask)| *mask != 0)
            .collect(),
    )
}

/// Probe `store` for the current content of each of `files`.
pub fn probe(
    db: &dyn Db,
    store: &CheckoutStore,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> Presence {
    let entries: Vec<_> = files.iter().map(|&file| StoreEntry::of(db, file)).collect();
    probe_paths(store, &entries, indexes)
}

/// Attach to each of `files` the entries `presence` found for its path,
/// compilation and content hash *as they are now*, so a probe taken before
/// an edit attaches nothing to the edited file. Returns how many files
/// gained a handle.
pub fn attach(
    db: &mut dyn Db,
    store: &Arc<CheckoutStore>,
    files: &[SourceFile],
    presence: &Presence,
) -> usize {
    let reader: Arc<dyn PersistedReader> = store.clone();
    let mut count = 0;
    for &file in files {
        vlie_common::cancellation::checkpoint();
        let entry = StoreEntry::of(db, file);
        let Some(&tables_mask) = presence.0.get(&entry) else {
            continue;
        };
        file.set_persisted(db).to(Some(Persisted {
            content_hash: entry.content_hash,
            tables_mask,
            reader: Arc::clone(&reader),
        }));
        count += 1;
    }
    count
}

/// One value [`persist`] writes: its index, the file it is of, its key and
/// its encoded bytes.
struct Fresh<'a> {
    index: &'a dyn StoredIndex,
    file: FileReference,
    key: Vec<u8>,
    bytes: Vec<u8>,
}

/// Write the values of `indexes` the store lacks for each of `files`, and
/// record that this checkout holds the files' content, in bounded write
/// transactions. The entries of content a file held before stay for the
/// checkouts that hold it still. Returns how many values were written.
///
/// # Errors
///
/// Returns `Err` when a write transaction fails, or a value has no encoding
/// or can't join the stored one, which then stays as it was. A stored value
/// that isn't valid marks the store corrupt, so the next open rebuilds it.
pub fn persist(
    db: &dyn Db,
    store: &CheckoutStore,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> Result<usize, StoreError> {
    const BATCH_FILES: usize = 512;
    let checkout = store.checkout();
    let own = checkout.id();
    let mut written = 0;
    let mut fresh: Vec<Fresh<'_>> = Vec::new();
    // Files with one text share a content entry, which one of them writes.
    let mut keyed: FxHashSet<(Table, Vec<u8>)> = FxHashSet::default();
    for chunk in files.chunks(BATCH_FILES) {
        fresh.clear();
        keyed.clear();
        let entries: Vec<StoreEntry> = chunk.iter().map(|&f| StoreEntry::of(db, f)).collect();
        let masks = present_masks(store, &entries, indexes);
        for ((&file, entry), mask) in chunk.iter().zip(&entries).zip(masks) {
            if entry.content_hash.is_unknown() {
                continue;
            }
            for &index in indexes {
                let table = index.table();
                let present = mask & table.bit() != 0;
                if present && (index.content_only() || index.is_current(db, file, &own)) {
                    continue;
                }
                let key = store.key(entry, table);
                if !keyed.insert((table, key.clone())) {
                    continue;
                }
                fresh.push(Fresh {
                    index,
                    file: store.reference(entry),
                    key,
                    bytes: index.encode(db, file)?,
                });
            }
        }
        let held = store.references(&entries);
        if fresh.is_empty() && store.holds_all(checkout, &held)? {
            continue;
        }
        let result = store.write(|w| {
            // First, so the merges below count this checkout as a holder.
            w.reference(checkout, &held)?;
            for value in &fresh {
                let (index, table) = (value.index, value.index.table());
                if index.content_only() {
                    w.put_raw(table, &value.key, &value.bytes)?;
                } else {
                    let holders = w.holders(&value.file)?;
                    w.update_raw(table, &value.key, |stored| {
                        index.merge(stored, &value.bytes, &own, &holders)
                    })?;
                }
            }
            Ok(())
        });
        match result {
            // A store this process may only read needs no record of the read.
            Err(StoreError::ReadOnly { .. }) if fresh.is_empty() => {}
            result => result?,
        }
        written += fresh.len();
    }
    Ok(written)
}

/// Serialized item trees for a batch check without a writable store.
struct MemoryReader {
    trees: FxHashMap<Box<[u8]>, Box<[u8]>>,
}

impl PersistedReader for MemoryReader {
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        if table == ItemTreeIndex::TABLE.name()
            && let Some(bytes) = self.trees.get(key)
        {
            return f(bytes);
        }
        false
    }

    /// Only item trees are held in memory, whose keys name no file.
    fn identity(&self, _: &str, _: Option<&vlie_salsa::CompilationId>) -> [u8; 16] {
        [0; 16]
    }

    fn is_corrupt(&self) -> bool {
        false
    }
}

/// Attach the current item trees to the inputs copied by a database rebuild.
/// A read-only or unavailable store leaves the missing trees in a shared
/// in-memory reader. Later rebuilds reuse the same handles.
pub fn carry_item_trees(db: &mut dyn Db, store: Option<&Arc<CheckoutStore>>, files: &[SourceFile]) {
    let index = erased::<ItemTreeIndex>();
    if let Some(store) = store {
        match persist(db, store, files, &[index]) {
            Ok(_) if load(db, store, files, &[index]) == files.len() => return,
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "keeping item trees in memory"),
        }
    }

    let mut trees = FxHashMap::default();
    let mut handles = Vec::new();
    for &file in files {
        let bytes = match index.encode(db, file) {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(%error, "an item tree is extracted again after a rebuild");
                continue;
            }
        };
        let hash = file.content_hash(db);
        let reading = reading(file.language(db), file.path(db));
        let key = entry_key(index.table(), &hash, reading, || [0; 16]);
        trees.insert(key.into_boxed_slice(), bytes.into_boxed_slice());
        handles.push((file, hash));
    }
    let reader: Arc<dyn PersistedReader> = Arc::new(MemoryReader { trees });
    for (file, content_hash) in handles {
        file.set_persisted(db).to(Some(Persisted {
            content_hash,
            tables_mask: ItemTreeIndex::TABLE.bit(),
            reader: Arc::clone(&reader),
        }));
    }
}

#[cfg(test)]
mod tests;
