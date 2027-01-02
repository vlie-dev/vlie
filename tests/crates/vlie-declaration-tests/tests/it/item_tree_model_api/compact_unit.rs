// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a compact compilation unit declares implicitly (JLS 7.3, 8.1.8).

use vlie_core::{FileId, Language};
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{
    ClassItem, ClassKind, Item, ItemTree, MemberItem, Modifiers, TypeRef, item_tree_of_text,
};
use vlie_salsa::TestDb;

use super::parse;

fn of_text(path: &str, text: &str, language: Language) -> ItemTree {
    item_tree_of_text(path, &parse(path, text, language), language)
}

fn class(tree: &ItemTree) -> &ClassItem {
    let [Item::Class(class)] = &*tree.items else {
        panic!("no single class: {tree:?}");
    };
    class
}

/// JLS 8.1.8 leaves the class's name to the host system, and javac takes the
/// file's name without its extension.
#[test]
fn the_implicit_class_is_named_after_its_file() {
    for (path, expected) in [
        ("App.java", "App"),
        ("/work/src/App.java", "App"),
        ("C:\\work\\App.java", "App"),
        ("/work.java/src/Main2.java", "Main2"),
        ("/work/App.v2.java", "App.v2"),
        // A path that names no Java file gives no name to take.
        ("/work/App.txt", "Main"),
        ("/work/App", "Main"),
        ("/work/App.java/", "Main"),
        ("", "Main"),
    ] {
        let tree = of_text(path, "int count; void main() {}", Language::Java);
        let class = class(&tree);
        assert_eq!(
            class.name.as_ref().map(|name| name.as_str()),
            Some(expected),
            "{path:?}"
        );
        assert_eq!(class.members.len(), 2, "{path:?}");
    }
}

/// JLS 8.1.8: the class is final, and nothing in the source spells it. A
/// class with the keyword is an ordinary one, also where its name is missing.
#[test]
fn only_a_class_without_the_keyword_is_implicit() {
    let implicit = Modifiers::FINAL | Modifiers::IMPLICIT;
    for (text, modifiers, name) in [
        ("void main() {}", implicit, Some("App")),
        ("import java.util.List; int a;", implicit, Some("App")),
        ("class {}", Modifiers::EMPTY, None),
        ("final class {}", Modifiers::FINAL, None),
        ("class Other {}", Modifiers::EMPTY, Some("Other")),
    ] {
        let tree = of_text("App.java", text, Language::Java);
        let class = class(&tree);
        assert_eq!(class.modifiers, modifiers, "{text}");
        assert_eq!(
            class.name.as_ref().map(|name| name.as_str()),
            name,
            "{text}"
        );
    }
    for text in ["interface {}", "enum {}", "@interface {}"] {
        let tree = of_text("App.java", text, Language::Java);
        let class = class(&tree);
        assert_eq!(class.name, None, "{text}");
        assert!(!class.modifiers.contains(Modifiers::IMPLICIT), "{text}");
    }
}

/// JLS 7.3: a type declared in a compact compilation unit is a member of the
/// implicit class, so a sealed one permits its subtypes by their qualified
/// names.
#[test]
fn permitted_subtypes_are_qualified_by_the_files_name() {
    let tree = of_text(
        "/src/Shapes.java",
        "void main() {} sealed interface S {} record A() implements S {} class B {}",
        Language::Java,
    );
    let class = class(&tree);
    let sealed = class.members.iter().find_map(|member| match member {
        MemberItem::Nested(nested) if nested.kind == ClassKind::Interface => Some(nested),
        _ => None,
    });
    let [
        TypeRef::Named {
            qualifier, name, ..
        },
    ] = &*sealed.expect("the sealed interface is a member").permits
    else {
        panic!("one permitted subtype: {sealed:?}");
    };
    let qualifier: Vec<_> = qualifier.iter().map(|name| name.as_str()).collect();
    assert_eq!(
        (qualifier.as_slice(), name.as_str()),
        (&["Shapes"][..], "A")
    );
}

/// A text parsed outside a database has the tree the query gives the same
/// file, apart from the file's id.
#[test]
fn a_loose_text_has_the_tree_of_its_file() {
    for (path, text, language) in [
        ("p/App.java", "void main() {} int a;", Language::Java),
        ("p/A.java", "package p; class A { int a; }", Language::Java),
        (
            "p/module-info.java",
            "module m { exports p; }",
            Language::Java,
        ),
        (
            "p/A.kt",
            "package p\nclass A(val a: Int)\nfun f() = 1",
            Language::Kotlin,
        ),
        (
            "p/a.kts",
            "val a = 1\nprintln(a)\nfun f() {}",
            Language::KotlinScript,
        ),
    ] {
        let mut db = TestDb::new();
        db.add_java("class First {}");
        let (file, id) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let queried = item_tree(db.db(), file);
        assert_eq!(queried.file, id, "{path}");
        let loose = of_text(path, text, language);
        assert_eq!(loose.file, FileId::new(0), "{path}");
        assert_eq!(ItemTree { file: id, ..loose }, **queried, "{path}");
    }
}
