// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type index's invalidation boundary with persisted declarations.

use std::any::Any;
use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;
use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_declaration_index::workspace_type_index;
use vlie_item_tree::persist::{
    CheckoutStore, ItemTreeIndex, TypeIndexPersist, erased, load, persist, stored,
};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Language, SharedArtifacts, SharedContent};
use vlie_store::Store;
use vlie_test_mocks::TestDb;

#[derive(Default)]
struct Slot {
    item_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    module_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
}

impl Slot {
    fn tree_slot(&self, module_info: bool) -> &OnceLock<Arc<dyn Any + Send + Sync>> {
        if module_info {
            &self.module_tree
        } else {
            &self.item_tree
        }
    }
}

impl SharedArtifacts for Slot {
    fn item_tree(&self, module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        self.tree_slot(module_info).get().map(Arc::clone)
    }

    fn set_item_tree(&self, module_info: bool, tree: Arc<dyn Any + Send + Sync>) {
        drop(self.tree_slot(module_info).set(tree));
    }

    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }

    fn set_word_filter(&self, _filter: Arc<dyn Any + Send + Sync>) {}
}

#[test]
fn body_edits_keep_the_type_and_facade_indexes_memoized() {
    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
    let indexes = [erased::<TypeIndexPersist>()];
    let java = "package sample; class JavaModel { int value() { return 0; } }";
    let kotlin =
        "@file:JvmName(\"KotlinApi\")\npackage sample\nclass KotlinModel\nfun value(): Int = 0";
    let mut cold = TestDb::new();
    let files = [cold.add_java(java).0, cold.add_kotlin(kotlin).0];
    assert_eq!(persist(cold.db(), &store, &files, &indexes).unwrap(), 2);

    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut warm = TestDb::with_logs(logs.clone());
    let java_file = warm.add_java(java).0;
    let kotlin_file = warm.add_kotlin(kotlin).0;
    warm.seal_workspace();
    assert_eq!(
        load(warm.db_mut(), &store, &[java_file, kotlin_file], &indexes),
        2
    );
    {
        let index = workspace_type_index(warm.db());
        for name in ["JavaModel", "KotlinModel", "KotlinApi"] {
            assert_eq!(index.lookup("sample", name).len(), 1);
        }
    }

    for (file, before) in [(java_file, java), (kotlin_file, kotlin)] {
        logs.lock().as_mut().unwrap().clear();
        warm.set_file_text(file, &before.replace('0', "123"));
        let index = workspace_type_index(warm.db());
        for name in ["JavaModel", "KotlinModel", "KotlinApi"] {
            assert_eq!(index.lookup("sample", name).len(), 1);
        }
        let logs = logs.lock();
        let executed = logs.as_ref().unwrap();
        assert!(
            executed
                .iter()
                .any(|entry| entry.contains("indexed_file_types"))
        );
        assert!(
            !executed.iter().any(|entry| {
                entry.contains("workspace_type_index") || entry.contains("source_facade_classes")
            }),
            "{executed:#?}"
        );
    }

    warm.set_file_text(java_file, &java.replace("JavaModel", "UpdatedModel"));
    warm.set_file_text(kotlin_file, &kotlin.replace("KotlinApi", "UpdatedApi"));
    let index = workspace_type_index(warm.db());
    assert!(index.lookup("sample", "JavaModel").is_empty());
    assert_eq!(index.lookup("sample", "UpdatedModel").len(), 1);
    assert!(index.lookup("sample", "KotlinApi").is_empty());
    assert_eq!(index.lookup("sample", "UpdatedApi").len(), 1);
}

#[test]
fn shared_item_tree_cache_hit_after_persisted_attach_does_not_violate_backdate() {
    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
    let type_only = [erased::<TypeIndexPersist>()];
    let both = [erased::<TypeIndexPersist>(), erased::<ItemTreeIndex>()];
    let kotlin = "package sample\nclass KotlinModel\nfun helper(): Int = 1\n";

    let mut cold = TestDb::new();
    let cold_file = cold.add_kotlin(kotlin).0;
    assert_eq!(persist(cold.db(), &store, &[cold_file], &both).unwrap(), 2);

    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    let shared = SharedContent {
        content_hash: ContentHash::of(kotlin),
        language: Language::Kotlin,
        artifacts: Arc::new(Slot::default()),
    };
    file.set_shared(db.db_mut()).to(Some(shared));
    db.seal_workspace();

    // First attach only `TypeIndexPersist` at a newer revision than `file.shared`,
    // then run the queries so `file_top_levels` / `unversioned_item_tree` miss
    // `ItemTreeIndex` and populate the shared `OnceLock`.
    assert_eq!(load(db.db_mut(), &store, &[file], &type_only), 1);
    assert_eq!(
        workspace_type_index(db.db())
            .lookup("sample", "KotlinModel")
            .len(),
        1
    );
    assert_eq!(
        vlie_declaration_index::source_callables_named(db.db(), "helper").len(),
        1
    );

    // Now attach both indexes (updating `file.persisted` in a newer revision)
    // and re-run all shared-artifact readers; none may trigger a Salsa backdate
    // violation when hitting the now-populated `OnceLock`.
    assert_eq!(load(db.db_mut(), &store, &[file], &both), 1);
    assert_eq!(
        workspace_type_index(db.db())
            .lookup("sample", "KotlinModel")
            .len(),
        1
    );
    assert_eq!(
        vlie_declaration_index::source_callables_named(db.db(), "helper").len(),
        1
    );
    assert_eq!(
        vlie_item_tree::queries::item_tree(db.db(), file)
            .items
            .len(),
        2
    );
}

/// A shared compact unit's synthesized permits are qualified by the
/// reader's file stem, even when the first reader loaded a stored tree.
#[test]
fn shared_compact_trees_adopt_the_reader_stem() {
    let text = "void main() {} sealed interface S {} record R() implements S {}";
    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
    let indexes = [erased::<ItemTreeIndex>()];
    let mut cold = TestDb::new();
    let first = cold.add_file_at("First.java", text, Language::Java).0;
    let second = cold.add_file_at("Second.java", text, Language::Java).0;
    cold.seal_workspace();
    let expected = [
        item_tree(cold.db(), first).clone(),
        item_tree(cold.db(), second).clone(),
    ];
    assert_ne!(expected[0], expected[1]);
    assert_eq!(
        persist(cold.db(), &store, &[first, second], &indexes).unwrap(),
        1
    );

    for warm in [false, true] {
        let shared = SharedContent {
            content_hash: ContentHash::of(text),
            language: Language::Java,
            artifacts: Arc::new(Slot::default()),
        };
        let mut db = TestDb::new();
        let first = db.add_file_at("First.java", text, Language::Java).0;
        let second = db.add_file_at("Second.java", text, Language::Java).0;
        for file in [first, second] {
            file.set_shared(db.db_mut()).to(Some(shared.clone()));
        }
        db.seal_workspace();
        if warm {
            assert_eq!(load(db.db_mut(), &store, &[first, second], &indexes), 2);
            for (file, tree) in [(first, &expected[0]), (second, &expected[1])] {
                assert_eq!(stored::<ItemTreeIndex>(db.db(), file).as_ref(), Some(tree));
            }
        }
        assert_eq!(item_tree(db.db(), first), &expected[0]);
        assert_eq!(item_tree(db.db(), second), &expected[1], "warm: {warm}");
    }
}

/// A module descriptor and a compilation unit with one text can parse
/// differently, so neither can populate the other's cached item tree.
#[test]
fn shared_item_trees_respect_the_java_parser_entry_point() {
    let text = "module m {} class A {}";
    let paths = ["module-info.java", "A.java"];
    let mut fresh = TestDb::new();
    let files = paths.map(|path| fresh.add_file_at(path, text, Language::Java).0);
    fresh.seal_workspace();
    let expected = files.map(|file| item_tree(fresh.db(), file).clone());
    assert_ne!(expected[0].items, expected[1].items);

    for order in [[0, 1], [1, 0]] {
        let shared = SharedContent {
            content_hash: ContentHash::of(text),
            language: Language::Java,
            artifacts: Arc::new(Slot::default()),
        };
        let mut db = TestDb::new();
        let files = paths.map(|path| db.add_file_at(path, text, Language::Java).0);
        for file in files {
            file.set_shared(db.db_mut()).to(Some(shared.clone()));
        }
        db.seal_workspace();
        for index in order {
            assert_eq!(
                item_tree(db.db(), files[index]),
                &expected[index],
                "producer: {}",
                paths[order[0]]
            );
        }
    }
}
