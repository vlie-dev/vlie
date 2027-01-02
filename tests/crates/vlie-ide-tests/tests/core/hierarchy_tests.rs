// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use std::sync::Arc;

use vlie_salsa::TestDb;

use vlie_ide_symbol_queries::navigation::NavTarget;

use vlie_ide_navigation_targets::navigation_ext::type_item;
use vlie_ide_symbol_queries::hierarchy::*;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn names(items: impl IntoIterator<Item = HierarchyItem>) -> Vec<String> {
    items.into_iter().map(|i| i.name.to_string()).collect()
}

fn in_workspace(destination: &Destination) -> &NavTarget {
    match destination {
        Destination::Workspace(target) => target,
        Destination::Library(location) => panic!("a library destination: {location:?}"),
    }
}

#[test]
fn supertypes_and_subtypes_follow_the_declarations() {
    let text = "interface Shape {}\nclass Base {}\nclass Square extends Base implements Shape {}\n\
                    class User { Shape make() { return new Shape() {}; } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let square = type_at(db.db(), file, at(text, "Square", 0)).unwrap();
    let supers: Vec<HierarchyItem> = supertypes(db.db(), square)
        .into_iter()
        .filter_map(|t| type_item(db.db(), t))
        .collect();
    assert_eq!(names(supers), ["Base", "Shape"]);

    let shape = type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
    let subs: Vec<HierarchyItem> = subtypes(db.db(), shape)
        .into_iter()
        .filter_map(|t| type_item(db.db(), t))
        .collect();
    assert_eq!(names(subs.clone()), ["Square", "<anonymous Shape>"]);
    assert!(subs[1].symbol.is_none());
    assert_eq!(
        in_workspace(&subs[1].target).focus_range.start(),
        at(text, "Shape()", 0)
    );
}

/// An object expression in a Kotlin property's accessor or in a
/// parameter's default value is a subtype like one in a function body.
#[test]
fn an_object_expression_in_an_accessor_or_default_value_is_a_subtype() {
    let text = "interface Shape\nval made: Shape get() = object : Shape {}\n\
                    fun draw(shape: Shape = object : Shape {}) {}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let shape = type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
    let subs: Vec<TextSize> = subtypes(db.db(), shape)
        .into_iter()
        .filter_map(|t| type_item(db.db(), t))
        .map(|item| in_workspace(&item.target).focus_range.start())
        .collect();
    assert_eq!(subs, [at(text, "Shape {}", 0), at(text, "Shape {}", 1)]);
}

/// An object expression that names its supertype through a typealias
/// another file declares is a subtype too, though its file never
/// spells the supertype's name.
#[test]
fn an_object_expression_through_a_typealias_is_a_subtype() {
    let decl = "package p\n\ninterface Callback\ntypealias Handler = Callback\n";
    let user = "package p\n\nval h = object : Callback {}\nfun direct() = object : Callback {}\nfun aliased() = object : Handler {}\n";
    let mut db = TestDb::new();
    let file = db
        .add_file_at("src/p/Decl.kt", decl, vlie_salsa::Language::Kotlin)
        .0;
    db.add_file_at("src/p/User.kt", user, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let callback = type_at(db.db(), file, at(decl, "Callback", 0)).unwrap();
    let subs: Vec<HierarchyItem> = subtypes(db.db(), callback)
        .into_iter()
        .filter_map(|t| type_item(db.db(), t))
        .collect();
    // The object in `h`, the one in `direct` and the one that names
    // `Callback` through `Handler`.
    assert_eq!(
        names(subs),
        [
            "<anonymous Callback>",
            "<anonymous Callback>",
            "<anonymous Handler>"
        ]
    );
}

/// The body of an enum constant is an anonymous class of its enum. Its
/// brace selects it, as the name before that is the constant's.
#[test]
fn an_enum_constant_body_is_a_subtype_of_its_enum() {
    let java = "enum E { A { void f() {} }; void f() {} }";
    let kotlin = "enum class E { A { override fun f() {} }; open fun f() {} }";
    for (text, language) in [
        (java, vlie_salsa::Language::Java),
        (kotlin, vlie_salsa::Language::Kotlin),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let subs = subtypes(db.db(), type_at(db.db(), file, at(text, "E", 0)).unwrap());
        assert_eq!(subs.len(), 1, "{text}");
        let item = type_item(db.db(), subs[0]).unwrap();
        assert_eq!(item.name, "<anonymous E>", "{text}");
        let Destination::Workspace(target) = item.target else {
            panic!("{text}");
        };
        assert_eq!(target.focus_range.start(), at(text, "{", 1), "{text}");
        let found = body_class_at(db.db(), file, target.focus_range.start());
        assert!(found == Some(subs[0]), "{text}");
    }
}

/// A warm start finds a type's subtypes from the stored edges, and reads
/// the item tree of no file whose types spell another supertype.
#[test]
fn warm_subtypes_read_only_the_files_the_edges_select() {
    use parking_lot::Mutex;
    use vlie_salsa::AvailabilityLevel;

    let texts = [
        ("p/Base.java", "package p; public class Base {}"),
        ("p/Sub.java", "package p; class Sub extends Base {}"),
        (
            "p/Anon.java",
            "package p; class Anon { Object o() { return new Base() {}; } }",
        ),
        (
            "p/Far.java",
            "package p; class Far extends Other { Base b; }",
        ),
    ];
    let open = |db: &mut TestDb| -> Vec<SourceFile> {
        let files = texts
            .iter()
            .map(|(path, text)| db.add_file_at(path, text, vlie_salsa::Language::Java).0)
            .collect();
        db.seal_workspace();
        files
    };
    let found = |db: &TestDb, base: SourceFile| {
        let base = type_at(db.db(), base, at(texts[0].1, "Base", 0)).unwrap();
        names(
            subtypes(db.db(), base)
                .into_iter()
                .filter_map(|t| type_item(db.db(), t)),
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::content_indexes();
    let mut cold = TestDb::new();
    let files = open(&mut cold);
    let expected = found(&cold, files[0]);
    assert_eq!(expected, ["Sub", "<anonymous Base>"]);
    vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();

    let logs = Arc::new(Mutex::new(None));
    let mut warm = TestDb::with_logs_at(logs.clone(), AvailabilityLevel::FullSemantic);
    let files = open(&mut warm);
    vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
    *logs.lock() = Some(Vec::new());
    assert_eq!(found(&warm, files[0]), expected);
    let ran = logs.lock().take().unwrap();
    let resolved = ran
        .iter()
        .filter(|e| e.contains("file_named_edges("))
        .count();
    assert_eq!(resolved, 1, "only `Sub.java` is resolved: {ran:#?}");
}

/// A class library's sources declare what types extend without naming it.
#[test]
fn an_implicit_supertype_in_the_workspace_has_its_subtypes() {
    use vlie_salsa::Language::{Java, Kotlin};
    let texts = [
        (
            "java/lang/Object.java",
            "package java.lang; public class Object {}",
            Java,
        ),
        (
            "java/lang/Enum.java",
            "package java.lang; public class Enum {}",
            Java,
        ),
        (
            "java/lang/Record.java",
            "package java.lang; public class Record {}",
            Java,
        ),
        (
            "java/lang/annotation/Annotation.java",
            "package java.lang.annotation; public interface Annotation {}",
            Java,
        ),
        ("p/Plain.java", "package p; class Plain {}", Java),
        ("p/Kind.java", "package p; enum Kind {}", Java),
        ("p/Pair.java", "package p; record Pair() {}", Java),
        ("p/Mark.java", "package p; @interface Mark {}", Java),
        ("kotlin/Any.kt", "package kotlin\nopen class Any", Kotlin),
        ("p/K.kt", "package p\nclass K", Kotlin),
    ];
    let open = |db: &mut TestDb| -> Vec<SourceFile> {
        let files = texts
            .iter()
            .map(|&(path, text, language)| db.add_file_at(path, text, language).0)
            .collect();
        db.seal_workspace();
        files
    };
    let assert_found = |db: &TestDb, files: &[SourceFile]| {
        for (at_file, name, subtype) in [
            (0, "Object", "Plain"),
            (1, "Enum", "Kind"),
            (2, "Record", "Pair"),
            (3, "Annotation {", "Mark"),
            (8, "Any", "K"),
        ] {
            let offset = at(texts[at_file].1, name, 0);
            let root = type_at(db.db(), files[at_file], offset).unwrap();
            let found = names(
                subtypes(db.db(), root)
                    .into_iter()
                    .filter_map(|t| type_item(db.db(), t)),
            );
            assert!(found.iter().any(|n| n == subtype), "{name}: {found:?}");
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::content_indexes();
    let mut cold = TestDb::new();
    let files = open(&mut cold);
    assert_found(&cold, &files);
    vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
    let mut warm = TestDb::new();
    let files = open(&mut warm);
    vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
    assert_found(&warm, &files);
}
