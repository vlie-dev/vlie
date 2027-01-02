// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a file adds to the workspace's indexes of types and facades.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_core::Language;
use vlie_item_tree::item_tree::ArchivedItemTree;
use vlie_item_tree::{FileTypes, indexed_file_types};
use vlie_salsa::TestDb;

use super::{script, tree};

fn types(text: &str, path: &str) -> FileTypes {
    FileTypes::from_tree(&tree(text), Language::Kotlin, path)
}

#[test]
fn a_file_adds_its_package_classes_and_facade() {
    let found = types(
        "package a.`in`.b\nclass B { class Nested }\ninterface A\nfun f() {}\n\
         object O\ntypealias T = Int\nenum class E",
        "/src/a/Foo.kt",
    );
    assert_eq!(
        found,
        FileTypes {
            package: "a.in.b".into(),
            classes: ["B", "A", "O", "E"].map(Into::into).into(),
            kotlin_facade: Some("FooKt".into()),
        }
    );
    let found = types("", "Foo.kt");
    assert_eq!(
        found,
        FileTypes {
            package: "".into(),
            classes: [].into(),
            kotlin_facade: None,
        }
    );
}

#[test]
fn a_class_without_a_name_is_left_out() {
    let found = types("class\nclass B\ninterface", "Foo.kt");
    assert_eq!(&found.classes[..], ["B"]);
}

#[test]
fn the_facade_is_named_after_the_last_part_of_the_path() {
    for path in [
        "foo.kt",
        "/a.b/foo.kt",
        r"C:\src\foo.kt",
        r"C:\src/mixed\foo.kt",
        "jar:file:///x.jar!/a/foo.kt",
    ] {
        let facade = types("fun f() {}", path).kotlin_facade;
        assert_eq!(facade.as_deref(), Some("FooKt"), "{path}");
    }
}

#[test]
fn only_a_kotlin_source_file_has_a_facade() {
    let text = "fun f() {}\nclass C";
    for language in [Language::KotlinScript, Language::Java, Language::Scala] {
        let found = FileTypes::from_tree(&script(text), language, "foo.kts");
        assert_eq!(found.kotlin_facade, None, "{language:?}");
        assert_eq!(&found.classes[..], ["C"], "{language:?}");
    }
    assert_eq!(types("class C", "foo.kt").kotlin_facade, None);
}

#[test]
fn a_stored_tree_has_the_package_of_the_live_one() {
    for (text, package) in [
        ("package a.`b c`.d", "a.b c.d"),
        ("package a", "a"),
        ("class C", ""),
    ] {
        let tree = tree(text);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&tree).unwrap();
        let stored = rkyv::access::<ArchivedItemTree, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(FileTypes::package(&tree), package);
        assert_eq!(FileTypes::archived_package(stored), package);
    }
}

#[test]
fn an_indexed_file_reads_as_its_tree_does() {
    let mut db = TestDb::new();
    let text = "package p\nclass C\nval x = 1";
    for (path, language) in [
        ("/src/Foo.kt", Language::Kotlin),
        ("/src/foo.kts", Language::KotlinScript),
    ] {
        let (file, _) = db.add_file_at(path, text, language);
        let indexed = indexed_file_types(db.db(), file);
        let tree = vlie_item_tree::queries::item_tree(db.db(), file);
        assert_eq!(*indexed, FileTypes::from_tree(tree, language, path));
        assert_eq!(*indexed, FileTypes::collect(db.db(), file));
    }
    let (java, _) = db.add_java("package q; class A {} interface B {}");
    let indexed = indexed_file_types(db.db(), java);
    assert_eq!((indexed.package.as_str(), indexed.classes.len()), ("q", 2));
}

#[test]
fn an_edit_reads_one_file_again_and_keeps_an_equal_result() {
    let log = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(log.clone());
    let (edited, _) = db.add_file_at("/src/A.kt", "package p\nclass C", Language::Kotlin);
    let (other, _) = db.add_file_at("/src/B.kt", "package p\nclass D", Language::Kotlin);
    let runs = |log: &Mutex<Option<Vec<String>>>| {
        let ran = log.lock().replace(Vec::new()).unwrap_or_default();
        ran.iter()
            .filter(|line| line.contains("indexed_file_types("))
            .count()
    };
    let before = std::ptr::from_ref(indexed_file_types(db.db(), other));
    indexed_file_types(db.db(), edited);
    assert_eq!(runs(&log), 2);

    db.set_file_text(edited, "package p\nclass C { fun f() = 1 }");
    assert_eq!(&indexed_file_types(db.db(), edited).classes[..], ["C"]);
    let after = std::ptr::from_ref(indexed_file_types(db.db(), other));
    assert_eq!(runs(&log), 1, "only the edited file is read again");
    assert!(std::ptr::eq(before, after));

    db.set_file_text(edited, "package p\nclass C { fun f() = 1 }\nclass N");
    assert_eq!(&indexed_file_types(db.db(), edited).classes[..], ["C", "N"]);
}
