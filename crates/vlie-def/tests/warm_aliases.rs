// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin package alias lookup with a populated workspace store.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_def::persist::{ItemTreeIndex, erased, load, persist};
use vlie_def::{TypeAliasLoc, package_type_alias};
use vlie_salsa::TestDb;
use vlie_store::Store;

#[test]
fn package_alias_lookup_leaves_alias_free_trees_archived_until_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    let indexes = [erased::<ItemTreeIndex>()];
    let plain = "package sample\nclass Ordinary { fun value() = 0 }";
    let alias = "package sample\nclass Model\ntypealias Entry = Model";
    let mut cold = TestDb::new();
    let files = [cold.add_kotlin(plain).0, cold.add_kotlin(alias).0];
    assert_eq!(persist(cold.db(), &store, &files, &indexes).unwrap(), 2);

    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut warm = TestDb::with_logs(logs.clone());
    let (plain, plain_id) = warm.add_kotlin(plain);
    let (alias, alias_id) = warm.add_kotlin(alias);
    warm.seal_workspace();
    assert_eq!(load(warm.db_mut(), &store, &[plain, alias], &indexes), 2);
    assert_eq!(
        package_type_alias(warm.db(), alias_id, "sample", "Entry"),
        Some(TypeAliasLoc::Source {
            file: alias_id,
            item_index: 1,
        })
    );
    let db: &mut dyn salsa::Database = warm.db_mut();
    let usage = db.memory_usage();
    assert_eq!(usage.queries["unversioned_item_tree"].count(), 1);

    logs.lock().as_mut().unwrap().clear();
    warm.set_file_text(
        plain,
        "package sample\nclass Ordinary { fun value() = 100 }",
    );
    assert_eq!(
        package_type_alias(warm.db(), alias_id, "sample", "Entry"),
        Some(TypeAliasLoc::Source {
            file: alias_id,
            item_index: 1,
        })
    );
    {
        let logs = logs.lock();
        let executed = logs.as_ref().unwrap();
        assert!(
            executed
                .iter()
                .any(|entry| entry.contains("file_type_aliases"))
        );
        assert!(
            !executed
                .iter()
                .any(|entry| entry.contains("source_type_aliases")),
            "{executed:#?}"
        );
    }

    warm.set_file_text(
        plain,
        "package sample\nclass Ordinary { fun value() = 100 }\ntypealias Added = Ordinary",
    );
    assert_eq!(
        package_type_alias(warm.db(), plain_id, "sample", "Added"),
        Some(TypeAliasLoc::Source {
            file: plain_id,
            item_index: 1,
        })
    );
}
