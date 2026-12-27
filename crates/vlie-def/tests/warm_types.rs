// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type index's invalidation boundary with persisted declarations.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_def::persist::{CheckoutStore, TypeIndexPersist, erased, load, persist};
use vlie_def::workspace_type_index;
use vlie_salsa::TestDb;
use vlie_store::Store;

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
    use std::any::Any;
    use std::sync::OnceLock;

    use salsa::Setter as _;
    use vlie_common::ContentHash;
    use vlie_def::persist::{ItemTreeIndex, TypeIndexPersist, erased, load, persist};
    use vlie_salsa::{Language, SharedArtifacts, SharedContent};

    #[derive(Default)]
    struct Slot {
        item_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    }
    impl SharedArtifacts for Slot {
        fn item_tree(&self) -> Option<Arc<dyn Any + Send + Sync>> {
            self.item_tree.get().map(Arc::clone)
        }
        fn set_item_tree(&self, tree: Arc<dyn Any + Send + Sync>) {
            drop(self.item_tree.set(tree));
        }
        fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
            None
        }
        fn set_word_filter(&self, _filter: Arc<dyn Any + Send + Sync>) {}
    }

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
    assert_eq!(vlie_def::source_callables_named(db.db(), "helper").len(), 1);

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
    assert_eq!(vlie_def::source_callables_named(db.db(), "helper").len(), 1);
    assert_eq!(vlie_def::queries::item_tree(db.db(), file).items.len(), 2);
}
