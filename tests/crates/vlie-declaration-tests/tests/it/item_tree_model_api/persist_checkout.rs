// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names a workspace's files have in the store it shares.

use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use vlie_core::{ContentHash, Language, logical_path};
use vlie_item_tree::persist::{StoreEntry, erased, persist, relative_path_below};
use vlie_salsa::{CompilationId, TestDb};
use vlie_store::{Keying, Table, content_key, path_key};

use super::persist::{Length, store_at};

fn entry(path: &str, language: Language, text: &str) -> StoreEntry {
    StoreEntry {
        path: path.into(),
        compilation: None,
        language,
        content_hash: ContentHash::of(text),
    }
}

/// One text read in two ways has two trees, so the ways have names of their
/// own, which no build may give to another.
#[test]
fn a_content_key_names_how_the_text_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let hash = ContentHash::of("x");
    let mut seen = BTreeSet::new();
    for (path, language, reading) in [
        ("a.txt", Language::Unknown, 0),
        ("p/module-info.java", Language::Java, 1),
        ("p/A.java", Language::Java, 2),
        ("p/A.kt", Language::Kotlin, 3),
        ("p/a.kts", Language::KotlinScript, 4),
        ("p/a.groovy", Language::Groovy, 5),
        ("p/a.scala", Language::Scala, 6),
        ("p/a.clj", Language::Clojure, 7),
    ] {
        let key = store.key(&entry(path, language, "x"), Table::ItemTree);
        assert_eq!(key, content_key(hash.as_bytes(), reading), "{path}");
        assert!(seen.insert(key), "{path}");
    }
    // Only Java has descriptors, and a place changes nothing else.
    for (path, language, same) in [
        ("module-info.java", Language::Kotlin, 3),
        ("q/B.java", Language::Java, 2),
        ("module-info.java/A.java", Language::Java, 2),
    ] {
        let key = store.key(&entry(path, language, "x"), Table::ItemTree);
        assert_eq!(key, content_key(hash.as_bytes(), same), "{path}");
    }
}

/// A path key changes with the file's place, its compilation and its text,
/// and with nothing else.
#[test]
fn a_path_key_names_the_place_and_the_compilation() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let base = entry("p/A.java", Language::Java, "x");
    let compiled = |module: &str, name: &str| StoreEntry {
        compilation: Some(CompilationId {
            module: module.into(),
            name: name.into(),
        }),
        ..base.clone()
    };
    let mut seen = BTreeSet::new();
    for entry in [
        base.clone(),
        entry("p/B.java", Language::Java, "x"),
        entry("p/A.java", Language::Java, "y"),
        compiled(":app", "main"),
        compiled(":app", "test"),
        compiled(":lib", "main"),
    ] {
        for table in [Table::Usage, Table::TypeIndex] {
            let reference = store.reference(&entry);
            let key = store.key(&entry, table);
            assert_eq!(key, path_key(&reference.identity, &reference.content));
            assert_eq!(reference.content, *entry.content_hash.as_bytes());
        }
        assert!(seen.insert(store.key(&entry, Table::Usage)), "{entry:?}");
    }
    let read_otherwise = StoreEntry {
        language: Language::Kotlin,
        ..base.clone()
    };
    assert_eq!(
        store.key(&read_otherwise, Table::Usage),
        store.key(&base, Table::Usage)
    );
    assert_eq!(Table::BodyCost.keying(), Keying::Other);
    assert_eq!(
        store.key(&base, Table::BodyCost),
        store.key(&base, Table::Usage)
    );
}

/// REQ-6223: a file and a module found by its directory have one name in
/// every worktree, and what is outside the worktree keeps its own.
#[test]
fn worktrees_name_their_files_alike() {
    let dir = tempfile::tempdir().unwrap();
    let stores = ["one", "one-more"].map(|name| {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        (
            store_at(&dir.path().join("store"), &root),
            logical_path(&root),
        )
    });
    let names = |path: &dyn Fn(&str) -> String, module: Option<&dyn Fn(&str) -> String>| {
        stores.each_ref().map(|(store, root)| {
            let compilation = module.map(|module| CompilationId {
                module: module(root).into(),
                name: "main".into(),
            });
            let entry = StoreEntry {
                compilation,
                ..entry(&path(root), Language::Java, "x")
            };
            store.reference(&entry).identity
        })
    };
    let inside = |root: &str| format!("{root}/src/A.java");
    let outside = |_: &str| "/elsewhere/A.java".to_owned();
    // A directory whose name starts with the worktree's is outside it.
    let beside = |root: &str| format!("{root}-not/A.java");
    let directory = |root: &str| format!("{root}/app");
    let gradle = |_: &str| ":app".to_owned();
    for (case, [one, more], alike) in [
        ("a file", names(&inside, None), true),
        (
            "a module's directory",
            names(&inside, Some(&directory)),
            true,
        ),
        ("a module's name", names(&inside, Some(&gradle)), true),
        ("a file elsewhere", names(&outside, None), true),
        ("a file beside", names(&beside, None), false),
        (
            "a module elsewhere",
            names(&inside, Some(&|root| format!("{root}-not"))),
            false,
        ),
    ] {
        assert_eq!(one == more, alike, "{case}");
    }
    let [(first, root), (second, _)] = &stores;
    let reader = first.reader();
    assert_eq!(
        reader.identity(&inside(root), None),
        first
            .reference(&entry(&inside(root), Language::Java, "x"))
            .identity
    );
    assert_ne!(first.checkout().id(), second.checkout().id());
    assert!(Arc::ptr_eq(first.shared(), second.shared()));
}

/// Attaching twice shares one reader, and no reader outlives its last user.
#[test]
fn a_reader_lives_as_long_as_someone_reads() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let first = store.reader();
    assert!(Arc::ptr_eq(&first, &store.reader()));
    let idle = Arc::downgrade(&first);
    drop(first);
    assert!(idle.upgrade().is_none());
    let next = store.reader();
    assert!(Arc::ptr_eq(&next, &store.reader()));
    assert!(!next.is_corrupt());
}

/// A name that is no table's reads nothing, and a value the caller refuses
/// marks the store.
#[test]
fn a_reader_serves_known_tables_and_reports_damage() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    store
        .write(|w| w.put_raw(Table::Usage, b"key", b"value"))
        .unwrap();
    let reader = store.reader();
    let mut seen = Vec::new();
    let mut take = |bytes: &[u8]| {
        seen.push(bytes.to_vec());
        true
    };
    assert!(reader.read_bytes("usage", b"key", &mut take));
    assert!(!reader.read_bytes("usage", b"other", &mut take));
    assert!(!reader.read_bytes("trigrams", b"key", &mut take));
    assert!(!reader.read_bytes("no_table", b"key", &mut take));
    assert_eq!(seen, [b"value"]);
    assert!(!reader.is_corrupt());
    assert!(!reader.read_bytes("usage", b"key", &mut |_| false));
    assert!(reader.is_corrupt() && store.is_corrupt());
}

/// A checkout holds what its last report names, without the files nobody
/// could read, and what it holds outlives a reclaim.
#[test]
fn a_checkout_holds_the_files_it_last_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = store_at(dir.path(), dir.path());
    let mut db = TestDb::new();
    let (a, _) = db.add_file_at("A.java", "class A {}", Language::Java);
    let (b, _) = db.add_file_at("B.java", "class B {}", Language::Java);
    db.seal_workspace();
    persist(db.db(), &store, &[a, b], &[erased::<Length>()]).unwrap();
    let [entry_a, entry_b] = [a, b].map(|file| StoreEntry::of(db.db(), file));
    let unknown = StoreEntry {
        content_hash: ContentHash::UNKNOWN,
        ..entry_a.clone()
    };
    let references = store.references(&[unknown, entry_b.clone()]);
    assert_eq!(references, [store.reference(&entry_b)]);

    let holds = |entry: &StoreEntry| {
        let references = [store.reference(entry)];
        store.holds_all(store.checkout(), &references).unwrap()
    };
    assert!(holds(&entry_a) && holds(&entry_b));
    store.hold_files(db.db(), &[b]);
    assert!(!holds(&entry_a) && holds(&entry_b));

    // A daily pass leaves what was in use lately, held or not.
    let kept = |entry: &StoreEntry| {
        let key = store.key(entry, Table::Trigrams);
        store.get_checked(Table::Trigrams, &key, |_| true)
    };
    store.reclaim_if_due();
    store.reclaim_if_due();
    assert!(kept(&entry_a) && kept(&entry_b));
    store.reclaim(std::time::Duration::ZERO).unwrap();
    assert!(kept(&entry_b));
}

/// A workspace whose directory is gone keeps the name it was opened by.
#[test]
fn a_missing_directory_names_its_checkout_by_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let store = store_at(&dir.path().join("store"), &missing);
    assert_eq!(store.checkout().root(), missing);
}

proptest! {
    /// Taking the worktree off a path and putting it back gives the path, and
    /// a path outside the worktree is never taken for one inside.
    #[test]
    fn a_relative_path_leads_back_to_its_file(
        root in "(/[a-z]{1,3}){1,3}",
        below in "[a-z]{1,3}(/[a-z]{1,3}){0,3}",
    ) {
        let inside = format!("{root}/{below}");
        for root in [root.clone(), format!("{root}/")] {
            prop_assert_eq!(relative_path_below(&root, &inside), &below);
            let beside = format!("{}{below}", root.trim_end_matches('/'));
            prop_assert_eq!(relative_path_below(&root, &beside), &beside);
        }
        prop_assert_eq!(relative_path_below("/", &inside), &inside[1..]);
    }
}
