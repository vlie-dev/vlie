// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a file declares as a whole, and one declaration read from its node.

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    FileAstId, Item, MemberItem, PackageName, class_item_from_node, extract_item_tree,
    java_anonymous_class_members, java_constructor_item_from_node, java_field_items_from_node,
    method_item_from_node,
};
use vlie_syntax_kind::SyntaxKind;

use super::{
    annotated_by, class, class_line, full_root, lines, member, method, node, root, top_classes,
    tree,
};

const FILE: FileId = FileId::new(9);

fn package(text: &str) -> Option<String> {
    let segments = |p: &PackageName| {
        let names: Vec<&str> = p.segments().iter().map(|n| n.as_str()).collect();
        names.join(".")
    };
    tree(text).package.as_ref().map(segments)
}

#[test]
fn a_file_keeps_its_package() {
    for (text, expected) in [
        ("package p;", Some("p")),
        ("package p.q.r;", Some("p.q.r")),
        ("package p /* c */ .\n q;", Some("p.q")),
        ("package p.q", Some("p.q")),
        ("@A package p;", Some("p")),
        ("package;", None),
        ("", None),
        ("class p {}", None),
    ] {
        assert_eq!(package(text).as_deref(), expected, "{text}");
    }
}

#[test]
fn a_packages_annotations_belong_to_the_file() {
    let file = tree("@A @p.B package q; @C class D {}");
    assert_eq!(annotated_by(&file.file_annotations), "@A @p.B");
    assert!(tree("package q; @C class D {}").file_annotations.is_empty());
}

#[test]
fn top_level_declarations_keep_their_order_and_kind() {
    let tree = tree(
        "class A {} ; interface B {} enum C {} record D() {} @interface E {} final class F {}",
    );
    let found: Vec<String> = top_classes(&tree).into_iter().map(class_line).collect();
    assert_eq!(
        found,
        [
            "class A",
            "interface B",
            "enum C",
            "record D()",
            "@interface E",
            "final class F",
        ]
    );
    assert_eq!(tree.items.len(), found.len());
}

#[test]
fn the_tree_names_the_file_it_was_read_for() {
    let tree = extract_item_tree(FILE, &root("class A {}"), Language::Java);
    assert_eq!(tree.file, FILE);
}

#[test]
fn a_language_with_no_collector_declares_nothing() {
    let root = root("package p; import a.B; @A class C {}");
    for language in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        let tree = extract_item_tree(FILE, &root, language);
        assert!(tree.items.is_empty(), "{language:?}");
        assert!(tree.imports.is_empty(), "{language:?}");
        assert!(tree.package.is_none(), "{language:?}");
        assert!(tree.file_annotations.is_empty(), "{language:?}");
    }
}

#[test]
fn a_method_read_from_its_node_is_the_one_its_class_declares() {
    let text = "class C { @A public <T extends X> int[] m(C this, final T t, int... i)[] throws E { return null; } }";
    let declared = class(text);
    let root = root(text);
    let declaration = node(&root, SyntaxKind::METHOD_DECL);
    let mut found = method_item_from_node(FILE, &declaration, Language::Java).expect("a method");
    assert_eq!(found.ast_id, FileAstId(0), "the node is all there is");
    let [MemberItem::Method(expected)] = &declared.members[..] else {
        panic!("one method: {declared:?}");
    };
    found.ast_id = expected.ast_id;
    assert_eq!(&found, expected);
}

#[test]
fn a_method_node_alone_has_no_owner_to_imply_modifiers() {
    let root = root("interface I { void m(); }");
    let declaration = node(&root, SyntaxKind::METHOD_DECL);
    let found = method_item_from_node(FILE, &declaration, Language::Java).expect("a method");
    assert_eq!(method(&found), "void m()");
}

#[test]
fn a_node_of_another_kind_declares_no_method_constructor_or_class() {
    let root = root("class C { C() {} void m() {} int f; }");
    let class = node(&root, SyntaxKind::CLASS_DECL);
    let constructor = node(&root, SyntaxKind::CONSTRUCTOR_DECL);
    let declared = node(&root, SyntaxKind::METHOD_DECL);
    assert!(method_item_from_node(FILE, &constructor, Language::Java).is_none());
    assert!(method_item_from_node(FILE, &class, Language::Java).is_none());
    assert!(java_constructor_item_from_node(FILE, &declared).is_none());
    assert!(java_constructor_item_from_node(FILE, &class).is_none());
    assert!(class_item_from_node(FILE, &declared, Language::Java).is_none());
    assert!(java_field_items_from_node(FILE, &class).is_empty());
    // A Java node is nothing of another language.
    for language in [Language::Groovy, Language::Unknown] {
        assert!(method_item_from_node(FILE, &declared, language).is_none());
        assert!(class_item_from_node(FILE, &class, language).is_none());
    }
    assert!(class_item_from_node(FILE, &class, Language::Kotlin).is_none());
}

#[test]
fn a_constructor_read_from_its_node_keeps_its_signature() {
    let root = root("record R(int a) { @A private R { } }");
    let declaration = node(&root, SyntaxKind::CONSTRUCTOR_DECL);
    let found = java_constructor_item_from_node(FILE, &declaration).expect("a constructor");
    assert_eq!(
        member(&MemberItem::Constructor(found)),
        "@A private new(int a)"
    );
}

#[test]
fn the_fields_of_one_declaration_are_read_from_its_node() {
    let root = root("class C { @A static int a = 1, b[]; }");
    let declaration = node(&root, SyntaxKind::FIELD_DECL);
    let found = java_field_items_from_node(FILE, &declaration);
    let ids: Vec<u32> = found.iter().map(|f| f.ast_id.0).collect();
    assert_eq!(ids, [0, 1]);
    let found: Vec<MemberItem> = found.into_iter().map(MemberItem::Field).collect();
    assert_eq!(lines(&found), ["@A static int a =", "@A static [int] b"]);
}

#[test]
fn an_anonymous_class_declares_what_a_named_one_would() {
    let body = "{ int a, b = 1; { } void m() {} class N {} enum E { X } }";
    let root = full_root(&format!("class C {{ Object o = new Object() {body}; }}"));
    let creation = node(&root, SyntaxKind::DECLARATOR);
    let members = java_anonymous_class_members(FILE, &node(&creation, SyntaxKind::CLASS_BODY));
    assert_eq!(
        lines(&members),
        lines(&class(&format!("class N {body}")).members)
    );
    assert_eq!(
        lines(&members),
        [
            "int a",
            "int b =",
            "{}",
            "void m() {}",
            "class N",
            "static enum E"
        ]
    );
}

#[test]
fn a_local_class_is_read_from_its_node() {
    for (written, kind, expected, members) in [
        (
            "final class L<T> extends B implements I { int f; }",
            SyntaxKind::CLASS_DECL,
            "final class L<T> extends B implements I",
            &["int f"][..],
        ),
        (
            "interface L { void m(); }",
            SyntaxKind::INTERFACE_DECL,
            "interface L",
            &["public abstract void m()"],
        ),
        (
            "enum L { A }",
            SyntaxKind::ENUM_DECL,
            "enum L",
            &[
                "A",
                "public static [L] values()",
                "public static L valueOf(String name)",
            ],
        ),
        (
            "record L(int a) { }",
            SyntaxKind::RECORD_DECL,
            "record L(int a)",
            &["new(int a)", "private final int a", "public int a()"],
        ),
    ] {
        let root = full_root(&format!("class C {{ void m() {{ {written} }} }}"));
        let block = node(&root, SyntaxKind::BLOCK);
        let found = class_item_from_node(FILE, &node(&block, kind), Language::Java)
            .unwrap_or_else(|| panic!("a class in {written}"));
        assert_eq!(class_line(&found), expected, "{written}");
        assert_eq!(lines(&found.members), members, "{written}");
    }
}

#[test]
fn an_annotation_interface_cannot_be_local() {
    // JLS 14.3.
    let root = root("@interface A {}");
    let declaration = node(&root, SyntaxKind::ANNOTATION_DECL);
    assert!(class_item_from_node(FILE, &declaration, Language::Java).is_none());
    assert!(matches!(
        &tree("@interface A {}").items[..],
        [Item::Class(_)]
    ));
}
