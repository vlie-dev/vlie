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
use rustc_hash::FxHashMap;
use salsa::Setter;
use vlie_common::FileId;
use vlie_salsa::{Db, Persisted, PersistedReader, SourceFile};
use vlie_store::{Store, StoreError, Table};

use crate::ItemTree;

mod workspace;

pub use workspace::{
    workspace_store_dir, workspace_store_dir_for_toolchain, workspace_store_dir_in,
};

/// One index computed from one file and stored under its path and content
/// hash.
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

    /// Adapt a stored value to this process, such as the file id it holds,
    /// since ids are assigned per process.
    fn adopt(_value: &mut Self::Value, _file: FileId) {}

    /// Whether a value depends on the compilation that compiles the file, as
    /// a resolved usage list does. Each compilation view of one shared source
    /// then keeps its own value under its own key, where a value computed
    /// from the content alone is stored once for every view.
    const PER_COMPILATION: bool = false;

    /// Whether [`Self::is_current`] depends on workspace state beyond the
    /// file's own content hash (such as the fingerprint of the declarations
    /// it reaches) and therefore must check the stored value before
    /// [`persist`] can skip writing it.
    const NEEDS_CURRENT_CHECK: bool = false;

    /// Whether a stored value still answers for the database as it is, for a
    /// value that depends on more than its file's content, such as a usage
    /// list resolved under other files' declarations. [`persist`] writes the
    /// current value over a stored one that isn't.
    fn is_current(_db: &dyn Db, _file: SourceFile) -> bool {
        true
    }
}

struct StoreReader(Arc<Store>);

impl PersistedReader for StoreReader {
    fn read_bytes(&self, table: &str, key: &[u8], f: &mut dyn FnMut(&[u8]) -> bool) -> bool {
        let Some(table) = Table::from_name(table) else {
            return false;
        };
        self.0.get_checked(table, key, f)
    }

    fn is_corrupt(&self) -> bool {
        self.0.is_corrupt()
    }
}

/// The stored value of index `I` for `file`, decoded lazily from the workspace
/// store while the file's content hash matches the one it was stored under.
pub fn stored<I: PerFileIndex>(db: &dyn Db, file: SourceFile) -> Option<Arc<I::Value>> {
    let mut value =
        with_archived::<I, _>(db, file, |v| rkyv::deserialize::<I::Value, Error>(v).ok())??;
    I::adopt(&mut value, file.file_id(db));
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
    let scope = I::PER_COMPILATION
        .then(|| file_compilation(db, file))
        .flatten();
    let key = vlie_store::file_key(&identity(file.path(db), scope.as_ref()), hash.as_bytes());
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

/// The compilation `file` belongs to, which its per-compilation values are
/// stored under.
fn file_compilation(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::CompilationId> {
    db.file_compilations()?.compilation_of(db, file.file_id(db))
}

/// A leading NUL separates scoped keys from every filesystem path. Lengths
/// distinguish modules and compilations even when their names contain colons.
fn identity(path: &str, compilation: Option<&vlie_salsa::CompilationId>) -> smol_str::SmolStr {
    match compilation {
        Some(id) => smol_str::format_smolstr!(
            "\0{}:{}:{}{}{path}",
            id.module.len(),
            id.name.len(),
            id.module,
            id.name,
        ),
        None => smol_str::SmolStr::new(path),
    }
}

/// An index with its value type erased, so one call loads or writes several
/// indexes together.
pub trait StoredIndex: Sync {
    /// The table its values are stored in.
    fn table(&self) -> Table;
    /// Whether each compilation view of a file keeps its own value.
    fn per_compilation(&self) -> bool;
    /// Whether a matching content hash is sufficient for reuse.
    fn content_only(&self) -> bool;
    /// The table version: the index's format and the build that wrote it.
    fn version(&self) -> u32;
    /// Encode a missing index unless its additional validity check succeeds.
    fn encode_fresh(&self, db: &dyn Db, file: SourceFile) -> Option<Vec<u8>>;
}

struct Erased<I>(PhantomData<fn() -> I>);

impl<I: PerFileIndex> StoredIndex for Erased<I> {
    fn per_compilation(&self) -> bool {
        I::PER_COMPILATION
    }
    fn content_only(&self) -> bool {
        !I::NEEDS_CURRENT_CHECK
    }
    fn table(&self) -> Table {
        I::TABLE
    }

    fn version(&self) -> u32 {
        build_version(I::FORMAT_VERSION)
    }

    fn encode_fresh(&self, db: &dyn Db, file: SourceFile) -> Option<Vec<u8>> {
        if I::NEEDS_CURRENT_CHECK && I::is_current(db, file) {
            return None;
        }
        rkyv::to_bytes::<Error>(I::current(db, file).as_ref())
            .ok()
            .map(|bytes| bytes.into_vec())
    }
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
    const FORMAT_VERSION: u32 = 21;
    type Value = ItemTree;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<ItemTree> {
        crate::queries::unversioned_item_tree(db, file).clone()
    }

    fn adopt(tree: &mut ItemTree, file: FileId) {
        tree.file = file;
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

/// Open the workspace's model- and toolchain-salted store in the user's cache.
///
/// The tables of `indexes` are brought to this build, or `None` is returned
/// when the store cannot be opened.
pub fn open_workspace_store(
    project_root: &Path,
    indexes: &[&dyn StoredIndex],
) -> Option<Arc<Store>> {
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
) -> Option<Arc<Store>> {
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
) -> Option<Arc<Store>> {
    let jdk = vlie_stubs::detect_jdk();
    let stdlib = vlie_stubs::detect_kotlin_stdlib();
    let directory =
        workspace::directory_for_model(project_root, cache, model, jdk.path(), stdlib.as_deref());
    let opened = Store::shared_retained(&directory).and_then(|store| {
        Store::remove_legacy_workspace_store(project_root);
        for index in indexes {
            store.use_table_version(index.table(), index.version())?;
        }
        Ok(store)
    });
    match opened {
        Ok(store) => Some(store),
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
    store: &Arc<Store>,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> usize {
    let probed = probe(db, store, files, indexes);
    attach(db, store, files, &probed)
}

/// One file as the store keys it: its path, the compilation that compiles
/// it, and its content hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreEntry {
    /// The file's path, as its input names it.
    pub path: smol_str::SmolStr,
    /// The compilation the file belongs to, if any.
    pub compilation: Option<vlie_salsa::CompilationId>,
    /// The hash of the file's content.
    pub content_hash: vlie_common::ContentHash,
}

impl StoreEntry {
    fn of(db: &dyn Db, file: SourceFile) -> Self {
        Self {
            path: file.path(db).clone(),
            compilation: file_compilation(db, file),
            content_hash: file.content_hash(db),
        }
    }

    /// The key of this file's value of `index`.
    fn key(&self, index: &dyn StoredIndex) -> (smol_str::SmolStr, Vec<u8>) {
        let compilation = index
            .per_compilation()
            .then_some(self.compilation.as_ref())
            .flatten();
        let identity = identity(&self.path, compilation);
        let key = vlie_store::file_key(&identity, self.content_hash.as_bytes());
        (identity, key)
    }
}

/// Which of a set of indexes a store holds for each file it was asked
/// about: the [`Table::bit`] mask of every table with an entry.
#[derive(Clone, Debug, Default)]
pub struct Presence(rustc_hash::FxHashMap<StoreEntryKey, u16>);

/// A probed file: its path, compilation and content hash.
type StoreEntryKey = (
    smol_str::SmolStr,
    Option<vlie_salsa::CompilationId>,
    vlie_common::ContentHash,
);

impl Presence {
    /// Whether the probe found a usable handle different from the file's current one.
    pub fn needs_attach(&self, db: &dyn Db, file: SourceFile) -> bool {
        let entry = StoreEntry::of(db, file);
        let hash = entry.content_hash;
        let mask = self.mask(entry);
        mask != 0
            && !file.persisted(db).is_some_and(|handle| {
                handle.content_hash == hash
                    && handle.tables_mask == mask
                    && !handle.reader.is_corrupt()
            })
    }

    fn mask(&self, entry: StoreEntry) -> u16 {
        self.0
            .get(&(entry.path, entry.compilation, entry.content_hash))
            .copied()
            .unwrap_or(0)
    }
}

/// Which tables of `indexes` hold a value for each of `entries`, probed in
/// one read transaction per key layout, without decoding any value.
fn present_masks(store: &Store, entries: &[StoreEntry], indexes: &[&dyn StoredIndex]) -> Vec<u16> {
    let mut masks = vec![0u16; entries.len()];
    for per_compilation in [false, true] {
        let group: Vec<&dyn StoredIndex> = indexes
            .iter()
            .copied()
            .filter(|index| index.per_compilation() == per_compilation)
            .collect();
        let Some(&first) = group.first() else {
            continue;
        };
        let tables: Vec<Table> = group.iter().map(|index| index.table()).collect();
        // Every index of one group keys a file alike.
        let keys: Vec<Vec<u8>> = entries.iter().map(|entry| entry.key(first).1).collect();
        for (mask, found) in masks.iter_mut().zip(store.present_masks(&keys, &tables)) {
            *mask |= found;
        }
    }
    masks
}

/// Probe `store` for `entries`, touching no database, so a worker can probe
/// before the files' inputs exist. Entries of unknown content are skipped.
pub fn probe_paths(
    store: &Store,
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
            .map(|(entry, mask)| ((entry.path, entry.compilation, entry.content_hash), mask))
            .collect(),
    )
}

/// Probe `store` for the current content of each of `files`.
pub fn probe(
    db: &dyn Db,
    store: &Store,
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
    store: &Arc<Store>,
    files: &[SourceFile],
    presence: &Presence,
) -> usize {
    let reader: Arc<dyn PersistedReader> = Arc::new(StoreReader(Arc::clone(store)));
    let mut count = 0;
    for &file in files {
        vlie_common::cancellation::checkpoint();
        let entry = StoreEntry::of(db, file);
        let content_hash = entry.content_hash;
        if content_hash.is_unknown() {
            continue;
        }
        let tables_mask = presence.mask(entry);
        if tables_mask == 0 {
            continue;
        }
        file.set_persisted(db).to(Some(Persisted {
            content_hash,
            tables_mask,
            reader: Arc::clone(&reader),
        }));
        count += 1;
    }
    count
}

/// One value [`persist`] writes: its table, the key prefix of its identity,
/// whose older entries it replaces, its key and its encoded bytes.
struct Fresh {
    table: Table,
    prefix: Vec<u8>,
    key: Vec<u8>,
    bytes: Vec<u8>,
}

/// Write the values of `indexes` the store lacks for each of `files`,
/// replacing the file's older entries, in bounded write transactions. Returns
/// how many values were written.
///
/// # Errors
///
/// Returns `Err` when a write transaction fails.
pub fn persist(
    db: &dyn Db,
    store: &Store,
    files: &[SourceFile],
    indexes: &[&dyn StoredIndex],
) -> Result<usize, StoreError> {
    const BATCH_FILES: usize = 512;
    let mut written = 0;
    let mut fresh: Vec<Fresh> = Vec::new();
    for chunk in files.chunks(BATCH_FILES) {
        fresh.clear();
        let entries: Vec<StoreEntry> = chunk.iter().map(|&f| StoreEntry::of(db, f)).collect();
        let masks = present_masks(store, &entries, indexes);
        for ((&file, entry), mask) in chunk.iter().zip(&entries).zip(masks) {
            if entry.content_hash.is_unknown() {
                continue;
            }
            for &index in indexes {
                if index.content_only() && mask & index.table().bit() != 0 {
                    continue;
                }
                if let Some(bytes) = index.encode_fresh(db, file) {
                    let (identity, key) = entry.key(index);
                    fresh.push(Fresh {
                        table: index.table(),
                        prefix: vlie_store::file_key_prefix(&identity),
                        key,
                        bytes,
                    });
                }
            }
        }
        if fresh.is_empty() {
            continue;
        }
        store.write(|w| {
            for value in &fresh {
                w.delete_prefix(value.table, &value.prefix)?;
                w.put_raw(value.table, &value.key, &value.bytes)?;
            }
            Ok(())
        })?;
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

    fn is_corrupt(&self) -> bool {
        false
    }
}

/// Attach the current item trees to the inputs copied by a database rebuild.
/// A read-only or unavailable store leaves the missing trees in a shared
/// in-memory reader. Later rebuilds reuse the same handles.
pub fn carry_item_trees(db: &mut dyn Db, store: Option<&Arc<Store>>, files: &[SourceFile]) {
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
        if let Some(bytes) = index.encode_fresh(db, file) {
            let hash = file.content_hash(db);
            let key = vlie_store::file_key(file.path(db), hash.as_bytes());
            trees.insert(key.into_boxed_slice(), bytes.into_boxed_slice());
            handles.push((file, hash));
        }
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
mod tests {
    use super::*;
    use vlie_common::{ContentHash, FileId};
    use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase};

    fn file(db: &VlieDatabase, id: u32, path: &str, text: &str) -> SourceFile {
        SourceFile::new(
            db,
            FileId::new(id),
            Arc::from(text),
            ContentHash::of(text),
            Language::Java,
            path.into(),
        )
    }

    /// REQ-9895, REQ-8304: a warm start reads the stored tree for an
    /// unchanged file and gets the tree a cold start extracts, with its own
    /// file id, and a changed file ignores the stored tree.
    #[test]
    fn a_stored_tree_serves_unchanged_content_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<ItemTreeIndex>()];
        let text = "package p; class A { void f() {} }";

        let mut cold = VlieDatabase::new();
        cold.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&cold, 1, "p/A.java", text);
        let expected = crate::queries::item_tree(&cold, a).clone();
        assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);

        let mut warm = VlieDatabase::new();
        warm.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&warm, 7, "p/A.java", text);
        let presence = probe(&warm, &store, &[a], &indexes);
        assert!(presence.needs_attach(&warm, a));
        assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
        assert!(!presence.needs_attach(&warm, a));
        let loaded = crate::queries::item_tree(&warm, a).clone();
        assert_eq!(loaded.file, FileId::new(7));
        assert_eq!(loaded.items, expected.items);
        // What was read is already stored, so nothing is written again.
        assert_eq!(persist(&warm, &store, &[a], &indexes).unwrap(), 0);

        let mut changed = VlieDatabase::new();
        changed.set_availability(AvailabilityLevel::FullyParsed);
        let b = file(&changed, 1, "p/A.java", "package p; class B {}");
        assert!(!presence.needs_attach(&changed, b));
        assert_eq!(load(&mut changed, &store, &[b], &indexes), 0);
    }

    /// ADR-0452 (#935): `load` probes key presence without deserializing
    /// stored payloads onto the heap; decoding happens lazily in `stored`
    /// only when a query reads that table.
    #[test]
    fn load_does_not_eagerly_deserialize_persisted_tables() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static DECODES: AtomicUsize = AtomicUsize::new(0);

        #[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize)]
        struct Counted(u32);

        impl<D: rkyv::rancor::Fallible + ?Sized> Deserialize<Counted, D> for ArchivedCounted {
            fn deserialize(&self, _: &mut D) -> Result<Counted, D::Error> {
                DECODES.fetch_add(1, Ordering::Relaxed);
                Ok(Counted(self.0.to_native()))
            }
        }

        struct CountingIndex;

        impl PerFileIndex for CountingIndex {
            const TABLE: Table = Table::Trigrams;
            const FORMAT_VERSION: u32 = 1;
            type Value = Counted;

            fn current(_db: &dyn Db, _file: SourceFile) -> Arc<Counted> {
                Arc::new(Counted(42))
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<CountingIndex>()];
        let text = "package p; class Lazy {}";

        let cold = VlieDatabase::new();
        let a = file(&cold, 1, "p/Lazy.java", text);
        assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);

        DECODES.store(0, Ordering::Relaxed);
        let mut warm = VlieDatabase::new();
        let a = file(&warm, 2, "p/Lazy.java", text);
        assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
        assert_eq!(
            with_archived::<CountingIndex, _>(&warm, a, |v| v.0.to_native()),
            Some(42)
        );
        assert_eq!(
            DECODES.load(Ordering::Relaxed),
            0,
            "load() must not eagerly deserialize persisted entries"
        );
        assert_eq!(
            stored::<CountingIndex>(&warm, a).as_deref(),
            Some(&Counted(42))
        );
        assert_eq!(DECODES.load(Ordering::Relaxed), 1);
    }

    /// A rebuild reads the extracted tree without parsing in either mode.
    #[test]
    fn a_rebuilt_database_reads_the_trees_carried_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let text = "package p; class A { void f() {} }";
        for store in [None, Some(&store)] {
            let mut db = VlieDatabase::new();
            db.set_availability(AvailabilityLevel::FullyParsed);
            let a = file(&db, 1, "p/A.java", text);
            db.insert_file(FileId::new(1), a);
            let expected = crate::queries::item_tree(&db, a).clone();
            carry_item_trees(&mut db, store, &[a]);
            assert!(a.persisted(&db).is_some());

            let logs = Arc::new(parking_lot::Mutex::new(None));
            let rebuilt = db.rebuild_into(VlieDatabase::with_logs(logs.clone()));
            *logs.lock() = Some(Vec::new());
            let a = rebuilt.lookup_file(FileId::new(1)).unwrap();
            let tree = crate::queries::item_tree(&rebuilt, a).clone();
            assert_eq!(tree.items, expected.items);
            let executed = logs.lock().take().unwrap();
            assert!(
                !executed
                    .iter()
                    .any(|e| e.contains("parse") || e.contains("cst")),
                "the rebuilt database read the carried tree (store: {}); ran {executed:#?}",
                store.is_some()
            );
        }
    }

    #[test]
    fn compilation_keys_do_not_alias_paths_or_other_module_names() {
        let view = |module: &str, name: &str| vlie_salsa::CompilationId {
            module: module.into(),
            name: name.into(),
        };
        let path = "p/Shared.java";
        let key = identity(path, Some(&view("app:main", "test")));
        assert_ne!(key, identity(path, Some(&view("app", "main:test"))));
        assert_ne!(key, identity("p/Shared.java\x01app:main:test", None));
    }

    /// Even a successfully validated archive can lose the transaction
    /// that supplied it when an extent check fails after the callback.
    #[cfg(unix)]
    #[test]
    fn a_failed_read_discards_the_archived_callbacks_result() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<TypeIndexPersist>()];
        let mut db = VlieDatabase::new();
        let source = file(&db, 1, "A.java", "class A {}");
        persist(&db, &store, &[source], &indexes).unwrap();
        assert_eq!(load(&mut db, &store, &[source], &indexes), 1);
        let data = std::fs::OpenOptions::new()
            .write(true)
            .open(store.path().join("data.mdb"))
            .unwrap();
        let count = with_archived::<TypeIndexPersist, _>(&db, source, |types| {
            let count = types.classes.len();
            data.set_len(0).unwrap();
            count
        });
        assert!(store.is_corrupt());
        assert_eq!(count, None);
    }

    /// REQ-8304: two compilation views of one shared source keep their own
    /// per-compilation values, which neither overwrites, and a restart reads
    /// each view's own value back.
    #[test]
    fn compilation_views_of_one_source_keep_their_own_values() {
        #[derive(Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
        struct Seen(String);

        struct PerView;

        impl PerFileIndex for PerView {
            const TABLE: Table = Table::Usage;
            const FORMAT_VERSION: u32 = 1;
            const PER_COMPILATION: bool = true;
            type Value = Seen;

            fn current(db: &dyn Db, file: SourceFile) -> Arc<Seen> {
                let name = file_compilation(db, file).map(|c| c.name.to_string());
                Arc::new(Seen(name.unwrap_or_default()))
            }
        }

        let views = |db: &mut VlieDatabase| {
            let text = "package p; class Shared {}";
            let main = file(db, 1, "p/Shared.java", text);
            let test = file(db, 2, "p/Shared.java", text);
            let id = |name: &str| vlie_salsa::CompilationId {
                module: "m".into(),
                name: name.into(),
            };
            let by_file = std::collections::BTreeMap::from([
                (FileId::new(1), id("main")),
                (FileId::new(2), id("test")),
            ]);
            let compilations = vlie_salsa::FileCompilations::new(db, by_file, Default::default());
            db.set_file_compilations(compilations);
            [main, test]
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<PerView>()];
        let mut cold = VlieDatabase::new();
        let files = views(&mut cold);
        assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 2);

        let mut warm = VlieDatabase::new();
        let files = views(&mut warm);
        assert_eq!(load(&mut warm, &store, &files, &indexes), 2);
        let seen: Vec<_> = files
            .iter()
            .map(|&f| stored::<PerView>(&warm, f).map(|v| v.0.clone()))
            .collect();
        assert_eq!(seen, [Some("main".to_owned()), Some("test".to_owned())]);
    }

    #[test]
    fn warm_types_need_no_item_tree_and_persistence_skips_existing_keys() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<TypeIndexPersist>()];
        let text = "package p; class A {} class B {}";
        let cold = VlieDatabase::new();
        let a = file(&cold, 1, "p/A.java", text);
        assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 1);
        assert_eq!(persist(&cold, &store, &[a], &indexes).unwrap(), 0);
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut warm = VlieDatabase::with_logs(logs.clone());
        let a = file(&warm, 4, "p/A.java", text);
        warm.set_availability(AvailabilityLevel::FullyParsed);
        let id = a.file_id(&warm);
        warm.insert_file(id, a);
        let workspace = vlie_salsa::Workspace::new(&warm, Arc::from([id]));
        warm.set_workspace(workspace);
        assert_eq!(load(&mut warm, &store, &[a], &indexes), 1);
        assert_eq!(crate::workspace_type_index(&warm).lookup("p", "B").len(), 1);
        assert_eq!(
            with_archived::<TypeIndexPersist, _>(&warm, a, |v| v.classes.len()),
            Some(2)
        );
        assert!(
            logs.lock()
                .as_ref()
                .unwrap()
                .iter()
                .all(|l| !l.contains("item_tree("))
        );
    }

    #[test]
    fn persist_writes_multiple_batches_past_chunk_size() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let indexes = [erased::<ItemTreeIndex>()];

        let mut cold = VlieDatabase::new();
        cold.set_availability(AvailabilityLevel::FullyParsed);
        let files: Vec<SourceFile> = (0..550u32)
            .map(|i| {
                file(
                    &cold,
                    i + 1,
                    &format!("p/C{i}.java"),
                    &format!("package p; class C{i} {{}}"),
                )
            })
            .collect();
        assert_eq!(persist(&cold, &store, &files, &indexes).unwrap(), 550);

        let mut warm = VlieDatabase::new();
        warm.set_availability(AvailabilityLevel::FullyParsed);
        let warm_files: Vec<SourceFile> = (0..550u32)
            .map(|i| {
                file(
                    &warm,
                    i + 1000,
                    &format!("p/C{i}.java"),
                    &format!("package p; class C{i} {{}}"),
                )
            })
            .collect();
        assert_eq!(load(&mut warm, &store, &warm_files, &indexes), 550);
    }
}
