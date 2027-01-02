// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lookups of Kotlin top-level declarations with a populated workspace
//! store.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::{
    SourceCallable, TypeAliasLoc, source_callables_named, source_package_members,
};
use vlie_declarations_kotlin::package_type_alias;
use vlie_item_tree::persist::{
    CheckoutStore, ItemTreeIndex, TypeIndexPersist, erased, load, persist,
};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_store::Store;
use vlie_test_mocks::TestDb;

/// How many item trees `db` holds.
fn trees(db: &mut TestDb) -> usize {
    let db: &mut dyn salsa::Database = db.db_mut();
    let usage = db.memory_usage();
    (usage.queries.get("unversioned_item_tree")).map_or(0, |query| query.count())
}

#[test]
fn package_alias_lookup_leaves_trees_archived_until_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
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
    let entry = Some(TypeAliasLoc::Source {
        file: alias_id,
        item_index: 1,
    });
    assert_eq!(
        package_type_alias(warm.db(), alias_id, "sample", "Entry"),
        entry
    );
    assert_eq!(trees(&mut warm), 0);

    logs.lock().as_mut().unwrap().clear();
    warm.set_file_text(
        plain,
        "package sample\nclass Ordinary { fun value() = 100 }",
    );
    assert_eq!(
        package_type_alias(warm.db(), alias_id, "sample", "Entry"),
        entry
    );
    {
        let logs = logs.lock();
        let executed = logs.as_ref().unwrap();
        let ran = |query: &str| executed.iter().any(|entry| entry.contains(query));
        assert!(ran("file_top_levels"), "{executed:#?}");
        assert!(!ran("unit_top_levels"), "{executed:#?}");
        assert!(!ran("package_units"), "{executed:#?}");
    }
    assert_eq!(trees(&mut warm), 1, "only the edited file has a tree");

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

/// The stored trees give the declarations the live ones do, in the same
/// order, and the lookups load none of them.
#[test]
fn stored_trees_give_the_declarations_of_live_ones() {
    let texts = [
        "package sample.api\nclass Model\nfun open(a: Int) {}\nprivate fun String.open() {}\n\
         internal val Model.size2: Int get() = 1\nprivate typealias Row = Model\n",
        "@file:JvmMultifileClass\n@file:JvmName(\"Api\")\npackage sample.api\n\
         fun open(b: Long) {}\nval size2 = 2\n",
        "@file:JvmName(\"Api\")\npackage sample.api\nfun open(c: Char) {}\ntypealias Row = Int\n",
        "fun open() {}\n",
    ];
    // Without the file identity, which both databases assign alike.
    let answers = |db: &VlieDatabase, files: &[SourceFile]| {
        let named: Vec<String> = ["open", "size2", "Row", "Model"]
            .into_iter()
            .flat_map(|name| source_callables_named(db, name))
            .map(|found| match found {
                SourceCallable::Member(m) => format!(
                    "{} {:?} {:?} {} {} {:?} {}",
                    m.package.text(db),
                    m.facade.fqn(db),
                    m.file,
                    m.item_index,
                    m.is_function,
                    m.visibility,
                    m.is_extension
                ),
                SourceCallable::TypeAlias(a) => format!(
                    "{} {:?} {} {:?}",
                    a.package.text(db),
                    a.file,
                    a.item_index,
                    a.visibility
                ),
            })
            .collect();
        let members = source_package_members(db, files[0].file_id(db), "sample.api", "open");
        let members: Vec<_> = members.iter().map(|m| (m.file, m.item_index)).collect();
        (named, members)
    };
    let dir = tempfile::tempdir().unwrap();
    let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
    let indexes = [erased::<ItemTreeIndex>(), erased::<TypeIndexPersist>()];
    let mut cold = TestDb::new();
    let files = texts.map(|text| cold.add_kotlin(text).0);
    cold.seal_workspace();
    let written = persist(cold.db(), &store, &files, &indexes).unwrap();
    assert_eq!(written, files.len() * indexes.len());
    let live = answers(cold.db(), &files);
    assert_eq!((live.0.len(), live.1.len()), (9, 4), "{live:#?}");

    let mut warm = TestDb::new();
    let files = texts.map(|text| warm.add_kotlin(text).0);
    warm.seal_workspace();
    assert_eq!(load(warm.db_mut(), &store, &files, &indexes), files.len());
    assert_eq!(answers(warm.db(), &files), live);
    assert_eq!(trees(&mut warm), 0);
}
