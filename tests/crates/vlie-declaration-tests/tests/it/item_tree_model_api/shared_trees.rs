// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One tree for every file with one text: who extracts it, who reads it, and
//! what becomes of it when a file changes or a query stops.

use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, OnceLock};

use salsa::{Cancelled, Setter as _};
use vlie_core::{ContentHash, FileId, Language};
use vlie_item_tree::persist::{ItemTreeIndex, carry_item_trees, detach, erased};
use vlie_item_tree::queries::{item_tree, shared_item_tree};
use vlie_item_tree::{Item, ItemTree, item_tree_of_text};
use vlie_salsa::{
    CallCancellation, Db, Persisted, SharedArtifacts, SharedContent, SourceFile, TestDb,
};
use vlie_store::{Table, content_key};
use vlie_test_mocks::MemoryPersistedReader;

use super::{Artifact, Log, SharedSlots, parse};

const MODULE: &str = "module m { exports p; }";
const COMPACT: &str = "void main() {} int count;";

/// Attach `slots` to `file` under the content it holds now.
fn share(db: &mut TestDb, file: SourceFile, slots: &Arc<impl SharedArtifacts + 'static>) {
    let shared = SharedContent {
        content_hash: file.content_hash(db.db()),
        language: file.language(db.db()),
        artifacts: Arc::clone(slots) as Arc<dyn SharedArtifacts>,
    };
    file.set_shared(db.db_mut()).to(Some(shared));
}

/// Give `file` another text and keep what it shares and has stored, as an
/// edit does before the two are looked up again.
fn edit(db: &mut TestDb, file: SourceFile, text: &str) {
    file.set_text(db.db_mut())
        .to(vlie_salsa::SourceText::from(text));
    file.set_content_hash(db.db_mut()).to(ContentHash::of(text));
}

/// The tree a file has by itself.
fn fresh(path: &str, id: FileId, text: &str, language: Language) -> ItemTree {
    let tree = item_tree_of_text(path, &parse(path, text, language), language);
    ItemTree { file: id, ..tree }
}

fn class_name(tree: &ItemTree) -> &str {
    let Item::Class(class) = &tree.items[0] else {
        panic!("no class: {tree:?}");
    };
    class.name.as_ref().expect("the class has a name").as_str()
}

/// The first reader of a text parses it, and every other file with it reads
/// that tree under its own id and name.
#[test]
fn a_text_is_parsed_once_for_all_its_files() {
    for (paths, text, language) in [
        (
            ["a/A.java", "b/A.java"],
            "class A { int x; }",
            Language::Java,
        ),
        (["a/One.java", "b/Two.java"], COMPACT, Language::Java),
        (
            ["a/module-info.java", "b/module-info.java"],
            MODULE,
            Language::Java,
        ),
        (
            ["a/A.kt", "b/B.kt"],
            "class A\nfun f() {}",
            Language::Kotlin,
        ),
    ] {
        let log = Log::default();
        let mut db = log.database();
        let files = paths.map(|path| db.add_file_at(path, text, language));
        db.seal_workspace();
        let slots = Arc::new(SharedSlots::default());
        for (file, _) in files {
            share(&mut db, file, &slots);
        }
        for (case, ((file, id), path)) in files.into_iter().zip(paths).enumerate() {
            log.names();
            let tree = item_tree(db.db(), file);
            assert_eq!(**tree, fresh(path, id, text, language), "{path}");
            let parses = log.take("diet_cst");
            assert_eq!(parses, usize::from(case == 0), "{path}");
        }
    }
}

/// A module descriptor's text reads as another tree in a file of any other
/// name, so the two never share one.
#[test]
fn a_descriptor_and_a_class_file_with_one_text_share_no_tree() {
    let mut db = TestDb::new();
    let (descriptor, a) = db.add_file_at("module-info.java", MODULE, Language::Java);
    let (class, b) = db.add_file_at("Other.java", MODULE, Language::Java);
    db.seal_workspace();
    let slots = Arc::new(SharedSlots::default());
    share(&mut db, descriptor, &slots);
    share(&mut db, class, &slots);
    assert!(matches!(
        &*item_tree(db.db(), descriptor).items,
        [Item::Module(_)]
    ));
    assert!(shared_item_tree(db.db(), class).is_none());
    assert_eq!(
        **item_tree(db.db(), class),
        fresh("Other.java", b, MODULE, Language::Java)
    );
    assert_eq!(
        **item_tree(db.db(), descriptor),
        fresh("module-info.java", a, MODULE, Language::Java)
    );
    assert!(slots.ordinary.get().is_some() && slots.module_info.get().is_some());
}

/// A slot for another text or language, or one that holds no tree, answers
/// for nothing.
#[test]
fn a_slot_answers_only_for_its_own_content() {
    let text = "class A {}";
    let hash = ContentHash::of(text);
    for (case, content_hash, language, used) in [
        ("its own", hash, Language::Java, true),
        ("another text", ContentHash::of("x"), Language::Java, false),
        ("another language", hash, Language::Kotlin, false),
        ("unknown", ContentHash::UNKNOWN, Language::Java, false),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_at("A.java", text, Language::Java);
        db.seal_workspace();
        let slots = Arc::new(SharedSlots::default());
        file.set_shared(db.db_mut()).to(Some(SharedContent {
            content_hash,
            language,
            artifacts: Arc::clone(&slots) as Arc<dyn SharedArtifacts>,
        }));
        let expected = fresh("A.java", id, text, Language::Java);
        assert_eq!(**item_tree(db.db(), file), expected, "{case}");
        assert_eq!(slots.ordinary.get().is_some(), used, "{case}");
        assert_eq!(shared_item_tree(db.db(), file).is_some(), used, "{case}");
    }

    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("A.java", text, Language::Java);
    db.seal_workspace();
    let slots = Arc::new(SharedSlots::default());
    slots.set_item_tree(false, Arc::new("no tree") as Artifact);
    share(&mut db, file, &slots);
    assert!(shared_item_tree(db.db(), file).is_none());
    assert_eq!(
        **item_tree(db.db(), file),
        fresh("A.java", id, text, Language::Java)
    );
}

/// Reading a sibling's shared tree runs no query for it, and is nothing
/// before someone extracts the tree.
#[test]
fn a_siblings_shared_tree_is_read_without_a_query() {
    let log = Log::default();
    let mut db = log.database();
    let (first, _) = db.add_file_at("a/One.java", COMPACT, Language::Java);
    let (second, b) = db.add_file_at("b/Two.java", COMPACT, Language::Java);
    let (apart, _) = db.add_file_at("c/Three.java", COMPACT, Language::Java);
    db.seal_workspace();
    let slots = Arc::new(SharedSlots::default());
    share(&mut db, first, &slots);
    share(&mut db, second, &slots);
    assert!(shared_item_tree(db.db(), second).is_none());
    item_tree(db.db(), first);
    log.names();
    let tree = shared_item_tree(db.db(), second).expect("the first file filled the slot");
    assert_eq!((tree.file, class_name(&tree)), (b, "Two"));
    assert!(shared_item_tree(db.db(), apart).is_none());
    assert_eq!(log.names(), [""; 0]);
}

#[salsa::tracked(returns(copy))]
fn reads_tree(db: &dyn Db, file: SourceFile) -> usize {
    item_tree(db, file).items.len()
}

/// After two files took their names from one shared tree, a body edit to one
/// gives it an equal tree, so nothing that reads either runs again.
#[test]
fn a_body_edit_after_adoption_changes_neither_file() {
    let log = Log::default();
    let mut db = log.database();
    let (edited, a) = db.add_file_at("a/One.java", COMPACT, Language::Java);
    let (other, b) = db.add_file_at("b/Two.java", COMPACT, Language::Java);
    db.seal_workspace();
    let slots = Arc::new(SharedSlots::default());
    share(&mut db, edited, &slots);
    share(&mut db, other, &slots);
    reads_tree(db.db(), edited);
    reads_tree(db.db(), other);
    let before = Arc::clone(item_tree(db.db(), other));
    assert_eq!(class_name(&before), "Two");
    log.names();

    // The shared tree still is of the text before, which no longer matches.
    edit(&mut db, edited, "void main() { run(); } int count;");
    reads_tree(db.db(), edited);
    reads_tree(db.db(), other);
    let ran = log.names();
    assert_eq!(ran.iter().filter(|name| *name == "item_tree").count(), 0);
    assert_eq!(ran.iter().filter(|name| *name == "reads_tree").count(), 0);
    assert_eq!(ran.iter().filter(|name| *name == "diet_cst").count(), 1);
    assert!(Arc::ptr_eq(&before, item_tree(db.db(), other)));

    // The edited text has slots of its own, which its tree doesn't fill again.
    let after = Arc::new(SharedSlots::default());
    share(&mut db, edited, &after);
    assert_eq!(class_name(item_tree(db.db(), edited)), "One");
    assert_eq!(item_tree(db.db(), edited).file, a);
    let Item::Class(stored) = &slots
        .ordinary
        .get()
        .unwrap()
        .downcast_ref::<ItemTree>()
        .unwrap()
        .items[0]
    else {
        panic!("no class");
    };
    assert_eq!(stored.name, None, "the shared tree names no file");
    edit(&mut db, edited, "void main() {} long count;");
    assert_ne!(item_tree(db.db(), edited).items, before.items);
    assert_eq!(item_tree(db.db(), other).file, b);
}

/// A file moves between what it shares, what is stored for it and its own
/// parse, and has one tree all along.
#[test]
fn a_tree_is_the_same_from_every_source() {
    for (path, text) in [
        ("p/A.java", "package p; class A { int x; }"),
        ("p/App.java", COMPACT),
        ("p/module-info.java", MODULE),
    ] {
        let log = Log::default();
        let mut db = log.database();
        let (file, _) = db.add_file_at(path, text, Language::Java);
        db.seal_workspace();
        reads_tree(db.db(), file);
        let live = Arc::clone(item_tree(db.db(), file));
        let parses = |db: &TestDb, case: &str| {
            log.names();
            reads_tree(db.db(), file);
            let ran = log.names();
            assert_eq!(**item_tree(db.db(), file), *live, "{path}: {case}");
            let count = |query: &str| ran.iter().filter(|name| *name == query).count();
            assert_eq!(count("reads_tree"), 0, "{path}: {case}");
            count("unversioned_item_tree")
        };

        carry_item_trees(db.db_mut(), None, &[file]);
        assert!(file.persisted(db.db()).is_some());
        assert_eq!(parses(&db, "stored"), 1, "{path}");

        let slots = Arc::new(SharedSlots::default());
        share(&mut db, file, &slots);
        assert_eq!(parses(&db, "stored, then shared"), 1, "{path}");
        let shared = slots.slot(path.ends_with("module-info.java")).get();
        assert!(shared.is_some(), "{path}");

        // What the store held is gone, and the slot still answers.
        detach(db.db_mut(), &[file]);
        assert_eq!(parses(&db, "shared alone"), 1, "{path}");
        file.set_shared(db.db_mut()).to(None);
        assert_eq!(parses(&db, "live again"), 1, "{path}");
    }
}

/// A stored value that is no tree costs the warm start alone, and the reader
/// is not asked again.
#[test]
fn a_damaged_stored_tree_is_extracted_again() {
    let text = "class A { int x; }";
    let hash = ContentHash::of(text);
    let key = content_key(hash.as_bytes(), 2).to_vec();
    let tree = fresh("A.java", FileId::new(0), text, Language::Java);
    for (case, bytes, parses) in [
        (
            "whole",
            rkyv::to_bytes::<rkyv::rancor::Error>(&tree)
                .unwrap()
                .into_vec(),
            0,
        ),
        ("damaged", vec![0xFF; 64], 1),
        ("empty", Vec::new(), 1),
    ] {
        let log = Log::default();
        let mut db = log.database();
        let (file, _) = db.add_file_at("A.java", text, Language::Java);
        let reader = Arc::new(MemoryPersistedReader::new());
        reader.insert(Table::ItemTree.name(), key.clone(), bytes);
        file.set_persisted(db.db_mut()).to(Some(Persisted {
            content_hash: hash,
            tables_mask: erased::<ItemTreeIndex>().table().bit(),
            reader: Arc::clone(&reader) as _,
        }));
        db.seal_workspace();
        assert_eq!(**item_tree(db.db(), file), tree, "{case}");
        assert_eq!(log.take("diet_cst"), parses, "{case}");
        let healthy = file
            .persisted(db.db())
            .unwrap()
            .has_table(Table::ItemTree.bit());
        assert_eq!(healthy, parses == 0, "{case}");
    }
}

/// A call that stops while the tree is being extracted leaves the slot empty,
/// and the next call extracts it whole.
#[test]
fn a_stopped_extraction_fills_no_slot() {
    for (path, text) in [("p/App.java", COMPACT), ("p/module-info.java", MODULE)] {
        let armed = Arc::new(AtomicBool::new(true));
        let call = Arc::new(CallCancellation::default());
        let (hook_armed, hook_call) = (Arc::clone(&armed), Arc::clone(&call));
        let mut db = TestDb::with_event_hook(move |event| {
            if let salsa::EventKind::WillExecute { database_key } = event.kind
                && format!("{database_key:?}").starts_with("diet_cst(")
                && hook_armed.swap(false, Ordering::AcqRel)
            {
                hook_call.cancel();
            }
        });
        let (file, id) = db.add_file_at(path, text, Language::Java);
        db.seal_workspace();
        let slots = Arc::new(SharedSlots::default());
        share(&mut db, file, &slots);
        let retry = db.db().clone();
        db.db_mut().set_call(Some(Arc::clone(&call)));
        let stopped = Cancelled::catch(AssertUnwindSafe(|| item_tree(db.db(), file).items.len()));
        assert!(
            matches!(stopped, Err(Cancelled::Local)),
            "{path}: {stopped:?}"
        );
        assert!(!armed.load(Ordering::Acquire), "{path}");
        assert!(slots.ordinary.get().is_none(), "{path}");
        assert!(slots.module_info.get().is_none(), "{path}");

        assert!(call.finish());
        assert_eq!(
            **item_tree(&retry, file),
            fresh(path, id, text, Language::Java)
        );
        assert!(
            slots
                .slot(path.ends_with("module-info.java"))
                .get()
                .is_some()
        );
    }
}

/// Slots whose first two reads wait for each other, so both find them empty.
struct RacingSlots {
    inner: SharedSlots,
    both: Barrier,
    reads: std::sync::atomic::AtomicUsize,
}

impl SharedArtifacts for RacingSlots {
    fn item_tree(&self, module_info: bool) -> Option<Artifact> {
        let found = self.inner.item_tree(module_info);
        if self.reads.fetch_add(1, Ordering::AcqRel) < 2 {
            self.both.wait();
        }
        found
    }

    fn set_item_tree(&self, module_info: bool, tree: Artifact) {
        self.inner.set_item_tree(module_info, tree);
    }

    fn word_filter(&self) -> Option<Artifact> {
        None
    }

    fn set_word_filter(&self, _: Artifact) {}
}

/// Two files that find the slot empty at once both extract the tree. One of
/// the two is kept, and each file still has its own id and name.
#[test]
fn files_that_fill_a_slot_at_once_keep_their_own_names() {
    for (paths, text) in [
        (["a/One.java", "b/Two.java"], COMPACT),
        (["a/module-info.java", "b/module-info.java"], MODULE),
    ] {
        let mut db = TestDb::new();
        let files = paths.map(|path| db.add_file_at(path, text, Language::Java));
        db.seal_workspace();
        let slots = Arc::new(RacingSlots {
            inner: SharedSlots::default(),
            both: Barrier::new(2),
            reads: 0.into(),
        });
        for (file, _) in files {
            share(&mut db, file, &slots);
        }
        let trees: Vec<Arc<ItemTree>> = std::thread::scope(|scope| {
            let readers = files.map(|(file, _)| {
                let snapshot = db.db().clone();
                scope.spawn(move || Arc::clone(item_tree(&snapshot, file)))
            });
            let trees = readers.map(|reader| reader.join().expect("a reader finishes"));
            trees.into()
        });
        for ((tree, (_, id)), path) in trees.iter().zip(files).zip(paths) {
            assert_eq!(**tree, fresh(path, id, text, Language::Java), "{path}");
        }
        let module_info = paths[0].ends_with("module-info.java");
        let empty: &OnceLock<Artifact> = slots.inner.slot(!module_info);
        assert!(empty.get().is_none(), "{text}");
        // A third file reads the tree that was kept.
        let (third, id) = db.add_file_at(
            if module_info {
                "c/module-info.java"
            } else {
                "c/Three.java"
            },
            text,
            Language::Java,
        );
        share(&mut db, third, &slots);
        let tree = shared_item_tree(db.db(), third).expect("the slot holds a tree");
        assert_eq!(tree.file, id, "{text}");
        if !module_info {
            assert_eq!(class_name(&tree), "Three");
        }
    }
}
