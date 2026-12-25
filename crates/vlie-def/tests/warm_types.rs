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
