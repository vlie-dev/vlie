// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a stored value of a file's index answers for the file, and how an
//! index joins, retires and carries its values.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use rkyv::rancor::Error;
use rustc_hash::FxHashSet;
use salsa::Setter as _;
use vlie_core::{ContentHash, Language};
use vlie_item_tree::Item;
use vlie_item_tree::persist::{
    CheckoutStore, ItemTreeIndex, PerFileIndex, StoredIndex, carry_item_trees, erased,
    file_compilation, load, open_workspace_store_for_toolchain_in, persist, stored, with_archived,
};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{
    CompilationId, Db, FileCompilations, Persisted, PersistedReader, SharedArtifacts,
    SharedContent, SourceFile, TestDb,
};
use vlie_store::{CheckoutId, Store, StoreError, Table, content_key, path_key};
use vlie_test_mocks::MemoryPersistedReader;

use super::{Log, SharedSlots};

/// A value of the indexes below.
#[derive(Clone, Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub(super) struct Note(pub(super) String);

/// A content-keyed index: how long the file's text is.
pub(super) struct Length;

impl PerFileIndex for Length {
    const TABLE: Table = Table::Trigrams;
    const FORMAT_VERSION: u32 = 1;
    type Value = Note;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<Note> {
        Arc::new(Note(file.content(db).len().to_string()))
    }

    fn adopt(value: &mut Note, db: &dyn Db, file: SourceFile) {
        value.0 = format!("{} of {}", value.0, file.path(db));
    }
}

/// [`Length`] in another format.
struct LengthInHex;

impl PerFileIndex for LengthInHex {
    const TABLE: Table = Table::Trigrams;
    const FORMAT_VERSION: u32 = 2;
    type Value = Note;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<Note> {
        Arc::new(Note(format!("{:x}", file.content(db).len())))
    }
}

/// A path-keyed index: where the file is and what compiles it.
pub(super) struct Place;

impl PerFileIndex for Place {
    const TABLE: Table = Table::Usage;
    const FORMAT_VERSION: u32 = 1;
    type Value = Note;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<Note> {
        let compilation = file_compilation(db, file).map(|id| id.name.to_string());
        let compilation = compilation.unwrap_or_default();
        Arc::new(Note(format!("{}@{compilation}", file.path(db))))
    }
}

/// An index whose values name the checkouts that read them. Its value is
/// never current, so each write joins the stored one.
pub(super) struct Claims;

#[derive(Clone, Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub(super) struct Claimed(pub(super) Vec<CheckoutId>);

impl PerFileIndex for Claims {
    const TABLE: Table = Table::SubtypeEdges;
    const FORMAT_VERSION: u32 = 1;
    const NEEDS_CURRENT_CHECK: bool = true;
    type Value = Claimed;

    fn current(_: &dyn Db, _: SourceFile) -> Arc<Claimed> {
        Arc::new(Claimed(Vec::new()))
    }

    fn is_current(_: &dyn Db, _: SourceFile, _: &CheckoutId) -> bool {
        false
    }

    fn merge(
        stored: Option<Claimed>,
        _: Claimed,
        checkout: &CheckoutId,
        holders: &FxHashSet<CheckoutId>,
    ) -> Claimed {
        let mut claims = stored.map_or_else(Vec::new, |stored| stored.0);
        claims.retain(|claim| claim != checkout && holders.contains(claim));
        claims.push(*checkout);
        Claimed(claims)
    }

    fn retire(mut stored: Claimed, holders: &FxHashSet<CheckoutId>) -> Option<Claimed> {
        stored.0.retain(|claim| holders.contains(claim));
        (!stored.0.is_empty()).then_some(stored)
    }
}

/// The store at `dir` as the workspace `root` uses it.
pub(super) fn store_at(dir: &Path, root: &Path) -> Arc<CheckoutStore> {
    CheckoutStore::new(Store::shared(dir).unwrap(), root)
}

pub(super) fn bytes<T>(value: &T) -> Vec<u8>
where
    T: for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                Error,
            >,
        >,
{
    rkyv::to_bytes::<Error>(value).unwrap().into_vec()
}

pub(super) fn attach_reader(
    db: &mut TestDb,
    file: SourceFile,
    tables_mask: u16,
    reader: &Arc<impl PersistedReader + 'static>,
) {
    let content_hash = file.content_hash(db.db());
    file.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash,
        tables_mask,
        reader: Arc::clone(reader) as Arc<dyn PersistedReader>,
    }));
}

/// Put each of `files` into the compilation named beside it.
pub(super) fn compile(db: &mut TestDb, files: &[(SourceFile, &str)]) {
    let by_file: BTreeMap<_, _> = files
        .iter()
        .map(|&(file, name)| {
            let id = CompilationId {
                module: ":app".into(),
                name: name.into(),
            };
            (file.file_id(db.db()), id)
        })
        .collect();
    let compilations = FileCompilations::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_file_compilations(compilations);
}

/// REQ-8304: a value answers for the exact content it was stored under, in a
/// table the store said it holds, when it is a valid archive.
#[test]
fn a_stored_value_answers_only_for_its_own_content() {
    let text = "class A {}";
    let hash = ContentHash::of(text);
    let bit = Table::Trigrams.bit();
    let other = ContentHash::of("other");
    for (case, stored_under, mask, value, expected) in [
        ("whole", hash, bit, bytes(&Note("10".into())), Some("10")),
        (
            "of another text",
            other,
            bit,
            bytes(&Note("10".into())),
            None,
        ),
        (
            "in a table that isn't there",
            hash,
            Table::ItemTree.bit(),
            bytes(&Note("10".into())),
            None,
        ),
        ("no archive", hash, bit, vec![0xFF; 3], None),
    ] {
        let (mut db, file) = TestDb::single_java(text);
        let reader = Arc::new(MemoryPersistedReader::new());
        reader.insert("trigrams", content_key(hash.as_bytes(), 2).to_vec(), value);
        file.set_persisted(db.db_mut()).to(Some(Persisted {
            content_hash: stored_under,
            tables_mask: mask,
            reader: reader as _,
        }));
        let mut asked = 0;
        let read = with_archived::<Length, _>(db.db(), file, |note| {
            asked += 1;
            note.0.as_str().to_owned()
        });
        assert_eq!(read.as_deref(), expected, "{case}");
        assert_eq!(asked, usize::from(expected.is_some()), "{case}");
        // `stored` also adapts the value to the file; reading in place can't.
        let path = file.path(db.db()).to_string();
        let adopted = expected.map(|value| Note(format!("{value} of {path}")));
        assert_eq!(
            stored::<Length>(db.db(), file).as_deref(),
            adopted.as_ref(),
            "{case}"
        );
    }
}

/// Content that couldn't be read has the unknown hash, which equals the one
/// of every other such file and so names no content.
#[test]
fn unknown_content_reads_no_stored_value() {
    let (mut db, file) = TestDb::single_java("class A {}");
    file.set_content_hash(db.db_mut()).to(ContentHash::UNKNOWN);
    let reader = Arc::new(MemoryPersistedReader::new());
    let key = content_key(ContentHash::UNKNOWN.as_bytes(), 2).to_vec();
    reader.insert("trigrams", key, bytes(&Note("10".into())));
    attach_reader(&mut db, file, Table::Trigrams.bit(), &reader);
    assert_eq!(stored::<Length>(db.db(), file), None);
}

/// A value the mask promises may be reclaimed by then, which is a miss and
/// no damage.
#[test]
fn a_missing_key_leaves_the_store_healthy() {
    let (mut db, file) = TestDb::single_java("class A {}");
    let reader = Arc::new(MemoryPersistedReader::new());
    attach_reader(&mut db, file, Table::Trigrams.bit(), &reader);
    assert_eq!(stored::<Length>(db.db(), file), None);
    assert!(!reader.is_corrupt());
    reader.insert(
        "trigrams",
        content_key(file.content_hash(db.db()).as_bytes(), 2).to_vec(),
        vec![0xFF],
    );
    assert_eq!(stored::<Length>(db.db(), file), None);
    assert!(reader.is_corrupt());
}

#[salsa::tracked(returns(clone))]
fn reads_length(db: &dyn Db, file: SourceFile) -> Option<String> {
    stored::<Length>(db, file).map(|note| note.0.clone())
}

#[salsa::tracked(returns(clone))]
fn reads_place(db: &dyn Db, file: SourceFile) -> Option<String> {
    stored::<Place>(db, file).map(|note| note.0.clone())
}

/// Moving a file to another compilation makes only the values that depend on
/// what compiles it be read again.
#[test]
fn a_content_table_depends_on_no_compilation() {
    let log = Log::default();
    let mut db = log.database();
    let (file, _) = db.add_file_at("p/A.java", "class A {}", Language::Java);
    db.seal_workspace();
    compile(&mut db, &[(file, "main")]);
    let hash = file.content_hash(db.db());
    let reader = Arc::new(MemoryPersistedReader::new());
    let note = |text: &str| bytes(&Note(text.into()));
    reader.insert(
        "trigrams",
        content_key(hash.as_bytes(), 2).to_vec(),
        note("10"),
    );
    for name in ["main", "test"] {
        let compilation = CompilationId {
            module: ":app".into(),
            name: name.into(),
        };
        let identity = reader.identity("p/A.java", Some(&compilation));
        let key = path_key(&identity, hash.as_bytes()).to_vec();
        reader.insert("usage", key, note(name));
    }
    let mask = Table::Trigrams.bit() | Table::Usage.bit();
    attach_reader(&mut db, file, mask, &reader);
    assert_eq!(
        reads_length(db.db(), file).as_deref(),
        Some("10 of p/A.java")
    );
    assert_eq!(reads_place(db.db(), file).as_deref(), Some("main"));
    log.names();

    compile(&mut db, &[(file, "test")]);
    assert_eq!(
        reads_length(db.db(), file).as_deref(),
        Some("10 of p/A.java")
    );
    assert_eq!(reads_place(db.db(), file).as_deref(), Some("test"));
    let ran = log.names();
    assert!(!ran.iter().any(|name| name == "reads_length"), "{ran:?}");
    assert!(ran.iter().any(|name| name == "reads_place"), "{ran:?}");
}

#[test]
fn an_erased_index_answers_as_its_type() {
    let length: &dyn StoredIndex = erased::<Length>();
    let claims: &dyn StoredIndex = erased::<Claims>();
    assert_eq!(length.table(), Table::Trigrams);
    assert_eq!(claims.table(), Table::SubtypeEdges);
    assert!(length.content_only() && !claims.content_only());
    assert!(length.retire().is_none() && claims.retire().is_some());
    // One build gives one format one version, and two formats two.
    assert_eq!(length.version(), erased::<Place>().version());
    assert_ne!(length.version(), erased::<LengthInHex>().version());

    let (db, file) = TestDb::single_java("class A {}");
    assert!(length.is_current(db.db(), file, &[0; 16]));
    assert!(!claims.is_current(db.db(), file, &[0; 16]));
    // What is stored is the value before it is adapted to a file.
    assert_eq!(
        length.encode(db.db(), file).unwrap(),
        bytes(&Note("10".into()))
    );
}

/// An index that records no readers stores the current value whatever was
/// there, as long as both are values.
#[test]
fn an_index_without_readers_replaces_its_value() {
    let index = erased::<Length>();
    let holders = FxHashSet::default();
    let (old, new) = (bytes(&Note("1".into())), bytes(&Note("2".into())));
    for stored in [None, Some(&old[..]), Some(&new[..])] {
        let merged = index.merge(stored, &new, &[0; 16], &holders).unwrap();
        assert_eq!(merged, new);
    }
    let damaged = index.merge(Some(&[0xFF]), &new, &[0; 16], &holders);
    assert!(
        matches!(damaged, Err(StoreError::Corrupt { table: "trigrams" })),
        "{damaged:?}"
    );
    let no_value = index.merge(Some(&old), &[0xFF], &[0; 16], &holders);
    assert!(
        matches!(no_value, Err(StoreError::Encoding(_))),
        "{no_value:?}"
    );
}

/// A claim of a checkout that no longer holds the text goes with the next
/// write or reclaim, and the last one takes the value with it.
#[test]
fn claims_last_as_long_as_their_checkout_holds_the_text() {
    let index = erased::<Claims>();
    let [a, b, c] = [[1; 16], [2; 16], [3; 16]];
    let claimed = |ids: &[CheckoutId]| bytes(&Claimed(ids.to_vec()));
    let holders = |ids: &[CheckoutId]| ids.iter().copied().collect::<FxHashSet<_>>();
    for (stored, held, expected) in [
        (None, vec![c], vec![c]),
        (Some(claimed(&[a, b])), vec![a, b, c], vec![a, b, c]),
        (Some(claimed(&[a, b])), vec![b, c], vec![b, c]),
        (Some(claimed(&[c, a])), vec![a, c], vec![a, c]),
    ] {
        let merged = index
            .merge(stored.as_deref(), &claimed(&[]), &c, &holders(&held))
            .unwrap();
        assert_eq!(merged, claimed(&expected));
    }

    let retire = index.retire().expect("claims are retired");
    for (held, left) in [
        (vec![a, b], Some(vec![a, b])),
        (vec![b, c], Some(vec![b])),
        (vec![c], None),
        (vec![], None),
    ] {
        let retired = retire(&claimed(&[a, b]), &holders(&held)).unwrap();
        assert_eq!(retired, left.map(|ids| claimed(&ids)), "{held:?}");
    }
    assert!(matches!(
        retire(&[0xFF; 5], &holders(&[a])),
        Err(StoreError::Corrupt {
            table: "subtype_edges"
        })
    ));
}

/// A compact unit's tree is stored before it takes its file's name, from the
/// slot it is shared in or from the parse.
#[test]
fn a_compact_unit_is_stored_without_a_name() {
    for shared in [false, true] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("p/App.java", "void main() {}", Language::Java);
        db.seal_workspace();
        if shared {
            let slots: Arc<dyn SharedArtifacts> = Arc::new(SharedSlots::default());
            let content = SharedContent {
                content_hash: file.content_hash(db.db()),
                language: Language::Java,
                artifacts: slots,
            };
            file.set_shared(db.db_mut()).to(Some(content));
        }
        let Item::Class(named) = &item_tree(db.db(), file).items[0] else {
            panic!("no class");
        };
        assert_eq!(named.name.as_ref().map(|name| name.as_str()), Some("App"));
        let current = ItemTreeIndex::current(db.db(), file);
        let Item::Class(unnamed) = &current.items[0] else {
            panic!("no class");
        };
        assert_eq!(unnamed.name, None, "shared: {shared}");
        assert_eq!(unnamed.members, named.members, "shared: {shared}");
    }
    // Any other tree is stored as it is.
    let (db, file) = TestDb::single_java("class A {}");
    assert!(Arc::ptr_eq(
        &ItemTreeIndex::current(db.db(), file),
        item_tree(db.db(), file)
    ));
}

/// A value another format wrote stays out of sight, and is there again for
/// a build of its own format.
#[test]
fn a_store_keeps_the_values_of_each_format_apart() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (mut db, file) = TestDb::single_java("class A {}");
    let mut found = |index: &'static dyn StoredIndex, write: bool| {
        let store = open_workspace_store_for_toolchain_in(
            root.path(),
            cache.path(),
            1,
            None,
            None,
            &[index],
        )
        .unwrap();
        let loaded = load(db.db_mut(), &store, &[file], &[index]);
        if write {
            persist(db.db(), &store, &[file], &[index]).unwrap();
        }
        loaded
    };
    assert_eq!(found(erased::<Length>(), true), 0, "an empty store");
    assert_eq!(found(erased::<Length>(), false), 1);
    assert_eq!(found(erased::<LengthInHex>(), false), 0);
    assert_eq!(found(erased::<Length>(), false), 1);
}

/// A cache that can't be written costs the warm start alone.
#[test]
fn a_cache_that_is_no_directory_opens_no_store() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::NamedTempFile::new().unwrap();
    let index = erased::<Length>();
    assert!(
        open_workspace_store_for_toolchain_in(root.path(), cache.path(), 1, None, None, &[index])
            .is_none()
    );
}

/// The stand-in reader for a rebuild without a store keeps one tree for each
/// text and way to read it, and serves it under each file's own id and name.
#[test]
fn carried_trees_are_read_under_each_files_own_name() {
    let log = Log::default();
    let mut db = log.database();
    let module = "module m { }";
    let files = [
        ("a/One.java", "void main() {}", Language::Java),
        ("b/Two.java", "void main() {}", Language::Java),
        ("module-info.java", module, Language::Java),
        ("Other.java", module, Language::Java),
        ("a.kt", "val a = 1", Language::Kotlin),
        ("a.kts", "val a = 1", Language::KotlinScript),
    ]
    .map(|(path, text, language)| db.add_file_at(path, text, language).0);
    db.seal_workspace();
    let live: Vec<_> = files
        .map(|file| Arc::clone(item_tree(db.db(), file)))
        .into();
    carry_item_trees(db.db_mut(), None, &files);
    log.names();
    for (file, live) in files.into_iter().zip(&live) {
        assert_eq!(stored::<ItemTreeIndex>(db.db(), file).as_ref(), Some(live));
    }
    assert!(!log.names().iter().any(|name| name == "diet_cst"));

    // The next rebuild finds the handles and attaches nothing.
    let handles = files.map(|file| file.persisted(db.db()).unwrap().reader);
    carry_item_trees(db.db_mut(), None, &files);
    for (file, handle) in files.into_iter().zip(&handles) {
        assert!(Arc::ptr_eq(
            &file.persisted(db.db()).unwrap().reader,
            handle
        ));
    }
}

/// A handle that answers for nothing any more isn't kept behind the carried
/// tree, and a healthy one is, for its own tables.
#[test]
fn a_carried_tree_keeps_only_a_handle_that_still_answers() {
    for (case, edited, corrupt, keeps) in [
        ("healthy", false, false, true),
        ("of an older text", true, false, false),
        ("corrupt", false, true, false),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("p/A.java", "class A {}", Language::Java);
        db.seal_workspace();
        compile(&mut db, &[(file, "main")]);
        let reader = Arc::new(MemoryPersistedReader::new());
        let compilation = file_compilation(db.db(), file);
        let identity = reader.identity("p/A.java", compilation.as_ref());
        let hash = file.content_hash(db.db());
        let key = path_key(&identity, hash.as_bytes()).to_vec();
        reader.insert("usage", key, bytes(&Note("kept".into())));
        attach_reader(&mut db, file, Table::Usage.bit(), &reader);
        if edited {
            db.set_file_text(file, "class A { int a; }");
        }
        if corrupt {
            reader.mark_corrupt();
        }
        carry_item_trees(db.db_mut(), None, &[file]);
        let handle = file.persisted(db.db()).unwrap();
        assert!(handle.has_table(Table::ItemTree.bit()), "{case}");
        assert_eq!(handle.has_table(Table::Usage.bit()), keeps, "{case}");
        let place = stored::<Place>(db.db(), file).map(|note| note.0.clone());
        assert_eq!(place.as_deref(), keeps.then_some("kept"), "{case}");
        assert!(stored::<ItemTreeIndex>(db.db(), file).is_some(), "{case}");

        // A store that fails later takes its own tables along, and never the
        // carried tree.
        reader.mark_corrupt();
        assert_eq!(stored::<Place>(db.db(), file), None, "{case}");
        assert!(stored::<ItemTreeIndex>(db.db(), file).is_some(), "{case}");
    }
}

/// With a store to write, the trees go there and no reader stands in for it.
#[test]
fn a_store_takes_the_carried_trees() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let (mut db, file) = TestDb::single_java("class A {}");
    carry_item_trees(db.db_mut(), Some(&store), &[file]);
    let handle = file.persisted(db.db()).unwrap();
    assert!(Arc::ptr_eq(&handle.reader, &store.reader()));
    assert_eq!(handle.tables_mask, Table::ItemTree.bit());
    let written = persist(db.db(), &store, &[file], &[erased::<ItemTreeIndex>()]);
    assert_eq!(written.unwrap(), 0, "the store holds the tree");
}
