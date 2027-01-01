// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_item_tree::{ClassKind, Item, ItemTree, PropertyItem, Visibility};
use vlie_item_tree::jvm_names::*;
use vlie_item_tree::{MemberItem, extract_item_tree};
use vlie_core::{FileId, Language};

fn tree(source: &str) -> ItemTree {
    use vlie_parse_queries::AstNode;
    let parse = vlie_parse_queries::parse_kotlin(source, vlie_parse_queries::ParseMode::Diet);
    let root = parse.tree().syntax().clone();
    extract_item_tree(FileId::new(0), &root, Language::Kotlin)
}

fn names(names: &[JvmName]) -> Vec<&str> {
    names.iter().map(|n| n.name.as_str()).collect()
}

fn top_property(tree: &ItemTree, wanted: &str) -> PropertyItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Property(p) if p.name.as_str() == wanted => Some(p.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn module_names_follow_kotlinc_normalization() {
    assert_eq!(normalize_module_name("core-lib.é$foo"), "core_lib_é_foo");
    assert_eq!(normalize_module_name("9-é²٢中𐐀́"), "9_é__中𐐀_");
}

#[test]
fn accessor_names_follow_the_compiler_rules() {
    assert_eq!(getter_name("name"), "getName");
    assert_eq!(setter_name("name"), "setName");
    assert_eq!(getter_name("isOpen"), "isOpen");
    assert_eq!(setter_name("isOpen"), "setOpen");
    assert_eq!(getter_name("island"), "getIsland");
    assert_eq!(setter_name("island"), "setIsland");
}

/// REQ-9917: the property names kotlinc gives Java getters.
#[test]
fn java_getters_read_as_kotlins_property_names() {
    let cases = [
        ("getName", Some("name")),
        ("setName", None),
        ("getX", Some("x")),
        ("getURL", Some("url")),
        ("getURLs", Some("urLs")),
        ("getHTMLText", Some("htmlText")),
        ("get_foo", Some("_foo")),
        ("getÄpfel", Some("Äpfel")),
        ("isOpen", Some("isOpen")),
        ("isOK", Some("isOK")),
        ("getaway", None),
        ("island", None),
        ("get", None),
        ("fetch", None),
    ];
    for (method, property) in cases {
        assert_eq!(
            kotlin_property_of_java_getter(method).as_deref(),
            property,
            "{method}"
        );
    }
}

/// REQ-9971: the setter kotlinc pairs with a getter, and the properties
/// an assignment names it by.
#[test]
fn java_setters_pair_with_their_getters() {
    for (getter, setter) in [
        ("getName", Some("setName")),
        ("getURL", Some("setURL")),
        ("isOpen", Some("setOpen")),
        ("setName", None),
        ("island", None),
    ] {
        assert_eq!(setter_of_java_getter(getter).as_deref(), setter, "{getter}");
    }
    assert_eq!(kotlin_properties_of_java_setter("setURL"), ["url", "isURL"]);
    assert_eq!(
        kotlin_properties_of_java_setter("setOpen"),
        ["open", "isOpen"]
    );
    assert!(kotlin_properties_of_java_setter("getName").is_empty());
    assert!(kotlin_properties_of_java_setter("setup").is_empty());
}

#[test]
fn a_file_with_top_level_members_has_a_facade() {
    let plain = tree("package p\nfun helper() {}\n");
    assert_eq!(
        facade_class(&plain, "string-utils.kt").unwrap().name,
        "String_utilsKt"
    );

    let named = tree("@file:JvmName(\"Strings\")\npackage p\nfun helper() {}\n");
    let facade = facade_class(&named, "StringUtils.kt").unwrap();
    assert_eq!((facade.name.as_str(), facade.pinned), ("Strings", true));

    assert!(facade_class(&tree("package p\nclass A\n"), "A.kt").is_none());
}

/// REQ-9905: a property is found under its accessor names, and
/// `@get:JvmName` pins the getter.
#[test]
fn a_property_projects_its_accessors() {
    let t = tree(
        "var title: String = \"\"\n\
         @get:JvmName(\"heading\") val caption: String = \"\"\n\
         private val hidden = 1\n\
         const val LIMIT = 3\n",
    );
    assert_eq!(
        names(&property(&top_property(&t, "title"), Container::TopLevel)),
        ["getTitle", "setTitle"]
    );
    let caption = property(&top_property(&t, "caption"), Container::TopLevel);
    assert_eq!(names(&caption), ["heading"]);
    assert!(caption[0].pinned);
    assert!(property(&top_property(&t, "hidden"), Container::TopLevel).is_empty());
    let limit = property(&top_property(&t, "LIMIT"), Container::TopLevel);
    assert_eq!(limit[0].kind, JvmNameKind::Field);
}

#[test]
fn function_projects_as_method_kind() {
    let t = tree("@JvmOverloads fun f(a: Int, b: Int = 1, c: Int = 2) {}\n");
    let Item::Function(f) = &t.items[0] else {
        panic!("expected a function");
    };
    let projected = function(f, Container::TopLevel);
    assert_eq!(projected[0].kind, JvmNameKind::Method);
    assert_eq!(projected[0].name, "f");
    assert!(projected[0].is_static);
}

#[test]
fn empty_module_name_emits_no_suffix_and_digit_facade_gets_underscore() {
    let mut jvm = JvmName {
        kind: JvmNameKind::Method,
        name: "foo".into(),
        is_static: false,
        pinned: false,
        suffix: Default::default(),
    };
    mangle(&mut jvm, None, Some(""));
    assert_eq!(jvm.name, "foo");
    assert!(jvm.suffix.is_empty());
    assert_eq!(
        internal_module_suffix(Some(""), Container::Class, Visibility::Internal, false),
        None
    );

    let plain = tree("fun helper() {}\n");
    assert_eq!(facade_class(&plain, "123.kt").unwrap().name, "_123Kt");
    assert_eq!(file_facade_class_name(&[], "1foo-bar.kt"), "_1foo_barKt");
}

#[test]
fn companion_lateinit_and_use_site_jvm_static_targets() {
    let t = tree(
        "class A { companion object {\n\
             lateinit var late: String\n\
             @get:JvmStatic var onlyGet: Int = 1\n\
             @set:JvmStatic var onlySet: Int = 1\n\
             var explicitGet: Int = 1\n\
                 @JvmStatic get() = field\n\
         } }\n",
    );
    let Item::Class(outer) = &t.items[0] else {
        panic!("expected a class");
    };
    let companion = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(c) if c.kind == ClassKind::CompanionObject => Some(c),
            _ => None,
        })
        .unwrap();
    let prop = |wanted: &str| {
        companion
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Property(p) if p.name.as_str() == wanted => Some(p),
                _ => None,
            })
            .unwrap()
    };

    let late = property(prop("late"), Container::Companion);
    let late_field = late.iter().find(|n| n.kind == JvmNameKind::Field).unwrap();
    assert!(late_field.is_static);

    let only_get = property(prop("onlyGet"), Container::Companion);
    assert!(
        only_get
            .iter()
            .find(|n| n.kind == JvmNameKind::Getter)
            .unwrap()
            .is_static
    );
    assert!(
        !only_get
            .iter()
            .find(|n| n.kind == JvmNameKind::Setter)
            .unwrap()
            .is_static
    );

    let only_set = property(prop("onlySet"), Container::Companion);
    assert!(
        !only_set
            .iter()
            .find(|n| n.kind == JvmNameKind::Getter)
            .unwrap()
            .is_static
    );
    assert!(
        only_set
            .iter()
            .find(|n| n.kind == JvmNameKind::Setter)
            .unwrap()
            .is_static
    );

    let explicit_get = property(prop("explicitGet"), Container::Companion);
    assert!(
        explicit_get
            .iter()
            .find(|n| n.kind == JvmNameKind::Getter)
            .unwrap()
            .is_static
    );
    assert!(
        !explicit_get
            .iter()
            .find(|n| n.kind == JvmNameKind::Setter)
            .unwrap()
            .is_static
    );
}

#[test]
fn a_companion_member_is_static_only_with_jvm_static() {
    let t =
        tree("class A { companion object { @JvmStatic fun make() = A(); fun plain() = 1 } }\n");
    let Item::Class(outer) = &t.items[0] else {
        panic!("expected a class");
    };
    let companion = outer
        .members
        .iter()
        .find_map(|m| match m {
            MemberItem::Nested(c) if c.kind == ClassKind::CompanionObject => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(names(&class(companion)), ["Companion"]);
    let statics: Vec<bool> = companion
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(function(f, Container::Companion)[0].is_static),
            _ => None,
        })
        .collect();
    assert_eq!(statics, [true, false]);
}
