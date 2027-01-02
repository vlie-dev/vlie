// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names under which Java sees what Kotlin declares, and the properties
//! Kotlin reads Java accessors as.

use vlie_item_tree::item_tree::ArchivedItemTree;
use vlie_item_tree::jvm_names::{
    Container, JvmName, JvmNameKind, archived_file_facade_class_name, class as class_names,
    facade_class, file_facade_class_name, function as function_names, getter_name,
    internal_module_suffix, kotlin_properties_of_java_setter, kotlin_property_of_java_getter,
    library_property, mangle, normalize_module_name, property as property_names,
    property_accessor_has, property_field_has, setter_name, setter_of_java_getter,
};
use vlie_item_tree::{MemberItem, Visibility};

use super::{class, function, property, tree};

const CONTAINERS: [Container; 4] = [
    Container::TopLevel,
    Container::Class,
    Container::Object,
    Container::Companion,
];

/// Each name as its kind and text, with `static` and `pinned` where they hold.
fn show(names: &[JvmName]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            let mut text = format!("{:?} {}", name.kind, name.name);
            if name.is_static {
                text.push_str(" static");
            }
            if name.pinned {
                text.push_str(" pinned");
            }
            text
        })
        .collect()
}

#[test]
fn a_files_facade_has_the_name_kotlinc_gives_it() {
    for (file, facade) in [
        ("Foo.kt", "FooKt"),
        ("foo.kt", "FooKt"),
        ("fooBar.kt", "FooBarKt"),
        ("a-b.kt", "A_bKt"),
        ("a.b.kt", "A_bKt"),
        ("Foo.kts.kt", "Foo_ktsKt"),
        ("_x.kt", "_xKt"),
        ("_.kt", "_Kt"),
        (".kt", "_Kt"),
        ("9a.kt", "_9aKt"),
        ("a9.kt", "A9Kt"),
        // Letters outside ASCII stay, and the first has its upper case.
        ("é.b.kt", "É_bKt"),
        ("中.kt", "中Kt"),
        ("ß.kt", "SSKt"),
        ("ŉ.kt", "ʼNKt"),
        ("ǆx.kt", "ǄxKt"),
        // A number or a mark that isn't an ASCII digit is no such character.
        ("²a.kt", "_aKt"),
        ("٢x.kt", "_xKt"),
        ("aⅣ.kt", "A_Kt"),
        ("x\u{301}y.kt", "X_yKt"),
        // Java starts no name with the first half of a surrogate pair.
        ("𐐀q.kt", "_𐐀qKt"),
        ("q𐐀.kt", "Q𐐀Kt"),
    ] {
        assert_eq!(file_facade_class_name(&[], file), facade, "{file}");
        assert_eq!(archived_file_facade_class_name(&[], file), facade);
    }
}

#[test]
fn a_file_annotation_names_the_facade() {
    for (annotation, facade) in [
        ("@file:JvmName(\"Z\")", "Z"),
        ("@file:[Suppress(\"x\") JvmName(\"Z\")]", "Z"),
        ("@file:kotlin.jvm.JvmName(name = \"Z\")", "Z"),
        // Without a known text the file's own name holds.
        ("@file:JvmName", "FooKt"),
        ("@file:JvmName(NAME)", "FooKt"),
        ("@file:JvmMultifileClass", "FooKt"),
        ("@file:Suppress(\"Z\")", "FooKt"),
    ] {
        let tree = tree(&format!("{annotation}\nfun f() {{}}"));
        let name = file_facade_class_name(&tree.file_annotations, "Foo.kt");
        assert_eq!(name, facade, "{annotation}");

        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&tree).unwrap();
        let stored = rkyv::access::<ArchivedItemTree, rkyv::rancor::Error>(&bytes).unwrap();
        let name = archived_file_facade_class_name(&stored.file_annotations, "Foo.kt");
        assert_eq!(name, facade, "a stored {annotation}");

        let pinned = if facade == "Z" { " pinned" } else { "" };
        assert_eq!(
            show(&[facade_class(&tree, "Foo.kt").unwrap()]),
            [format!("FacadeClass {facade} static{pinned}")]
        );
    }
}

#[test]
fn only_functions_and_properties_need_a_facade() {
    for (text, has_facade) in [
        ("fun f() {}", true),
        ("val p = 1", true),
        ("class C\nprivate fun f() {}", true),
        ("class C { fun f() {} }", false),
        ("object O", false),
        ("typealias T = Int", false),
        ("@file:JvmName(\"Z\")\nclass C", false),
        ("", false),
    ] {
        let facade = facade_class(&tree(text), "Foo.kt");
        assert_eq!(facade.is_some(), has_facade, "{text}");
    }
}

#[test]
fn a_property_has_accessors_unless_java_reads_its_field() {
    for (text, top_level, in_class) in [
        ("val a = 1", vec!["Getter getA static"], vec!["Getter getA"]),
        (
            "var a = 1",
            vec!["Getter getA static", "Setter setA static"],
            vec!["Getter getA", "Setter setA"],
        ),
        (
            "var isOpen = true",
            vec!["Getter isOpen static", "Setter setOpen static"],
            vec!["Getter isOpen", "Setter setOpen"],
        ),
        (
            "var a = 1\n private set",
            vec!["Getter getA static"],
            vec!["Getter getA"],
        ),
        (
            "var a = 1\n internal set",
            vec!["Getter getA static", "Setter setA static"],
            vec!["Getter getA", "Setter setA"],
        ),
        // Java can't see a private property, whose field has no accessors.
        ("private var a = 1", vec![], vec![]),
        (
            "const val a = 1",
            vec!["Field a static"],
            vec!["Field a static"],
        ),
        (
            "@JvmField val a = 1",
            vec!["Field a static"],
            vec!["Field a"],
        ),
        (
            "@field:JvmField val a = 1",
            vec!["Field a static"],
            vec!["Field a"],
        ),
        (
            "@get:JvmField val a = 1",
            vec!["Getter getA static"],
            vec!["Getter getA"],
        ),
        (
            "lateinit var a: A",
            vec!["Getter getA static", "Setter setA static", "Field a static"],
            vec!["Getter getA", "Setter setA", "Field a"],
        ),
    ] {
        let p = property(text);
        assert_eq!(show(&property_names(&p, Container::TopLevel)), top_level);
        assert_eq!(show(&property_names(&p, Container::Class)), in_class);
    }
}

#[test]
fn the_field_of_an_objects_property_is_static() {
    for (text, in_object, in_companion) in [
        ("const val a = 1", "Field a static", "Field a static"),
        ("@JvmField val a = 1", "Field a static", "Field a static"),
    ] {
        let p = property(text);
        assert_eq!(show(&property_names(&p, Container::Object)), [in_object]);
        assert_eq!(
            show(&property_names(&p, Container::Companion)),
            [in_companion]
        );
    }
    let p = property("lateinit var a: A");
    for container in [Container::Object, Container::Companion] {
        assert_eq!(
            show(&property_names(&p, container)),
            ["Getter getA", "Setter setA", "Field a static"],
            "{container:?}"
        );
    }
}

#[test]
fn a_jvm_name_pins_the_accessor_it_targets() {
    for (text, kept) in [
        (
            "@get:JvmName(\"g\") var a = 1",
            ["Getter g pinned", "Setter setA"],
        ),
        (
            "@set:JvmName(\"s\") var a = 1",
            ["Getter getA", "Setter s pinned"],
        ),
        (
            "@get:JvmName(\"g\") @set:JvmName(\"s\") var a = 1",
            ["Getter g pinned", "Setter s pinned"],
        ),
        (
            "var a = 1\n @JvmName(\"g\") get\n @JvmName(\"s\") set",
            ["Getter g pinned", "Setter s pinned"],
        ),
        (
            "var a = 1\n @JvmName(\"s\") set",
            ["Getter getA", "Setter s pinned"],
        ),
        // A name for the property itself isn't one for an accessor.
        ("@JvmName(\"g\") var a = 1", ["Getter getA", "Setter setA"]),
        (
            "@get:Other(\"g\") var a = 1",
            ["Getter getA", "Setter setA"],
        ),
    ] {
        let p = property(text);
        assert_eq!(show(&property_names(&p, Container::Class)), kept, "{text}");
    }
}

#[test]
fn jvm_static_reaches_the_accessor_it_targets() {
    for (text, getter, setter) in [
        ("@JvmStatic var a = 1", true, true),
        ("@get:JvmStatic var a = 1", true, false),
        ("@set:JvmStatic var a = 1", false, true),
        ("var a = 1\n @JvmStatic get", true, false),
        ("var a = 1\n @JvmStatic set", false, true),
        ("@field:JvmStatic var a = 1", false, false),
        ("var a = 1", false, false),
    ] {
        let p = property(text);
        assert_eq!(property_accessor_has(&p, false, "JvmStatic"), getter);
        assert_eq!(property_accessor_has(&p, true, "JvmStatic"), setter);
        let names = property_names(&p, Container::Object);
        let statics: Vec<_> = names.iter().map(|name| name.is_static).collect();
        assert_eq!(statics, [getter, setter], "{text}");
    }
    let has = |text: &str| property_field_has(&property(text), "JvmField");
    assert!(has("@JvmField val a = 1") && has("@field:JvmField val a = 1"));
    assert!(!has("@get:JvmField val a = 1") && !has("@Other val a = 1"));
}

#[test]
fn a_function_keeps_its_name_unless_an_annotation_gives_one() {
    for (text, name, pinned) in [
        ("fun f() {}", "f", false),
        ("@JvmName(\"g\") fun f() {}", "g", true),
        ("@JvmName fun f() {}", "f", false),
        ("@Other(\"g\") fun f() {}", "f", false),
    ] {
        let f = function(text);
        for container in CONTAINERS {
            let is_static = container == Container::TopLevel;
            assert_eq!(
                function_names(&f, container),
                [JvmName {
                    kind: JvmNameKind::Method,
                    name: name.into(),
                    is_static,
                    pinned,
                    suffix: "".into(),
                }],
                "{text} in {container:?}"
            );
        }
    }
    let f = function("@JvmStatic fun f() {}");
    assert_eq!(
        show(&function_names(&f, Container::Companion)),
        ["Method f static"]
    );
    let f = function("private fun f() {}");
    assert_eq!(
        show(&function_names(&f, Container::TopLevel)),
        ["Method f static"]
    );
    assert!(function_names(&f, Container::Class).is_empty());
    assert!(function_names(&f, Container::Companion).is_empty());
}

#[test]
fn an_object_adds_the_field_that_holds_it() {
    assert_eq!(
        show(&class_names(&class("object O"))),
        ["InstanceField INSTANCE static"]
    );
    for (text, name) in [("", "Companion"), ("Named", "Named")] {
        let outer = class(&format!("class C {{ companion object {text} }}"));
        let [MemberItem::Nested(companion)] = &outer.members[..] else {
            panic!("{outer:?}");
        };
        assert_eq!(
            show(&class_names(companion)),
            [format!("CompanionField {name} static")]
        );
        assert!(class_names(&outer).is_empty());
    }
    for text in [
        "class C",
        "interface C",
        "enum class C",
        "annotation class C",
    ] {
        assert!(class_names(&class(text)).is_empty(), "{text}");
    }
}

#[test]
fn a_library_property_has_the_names_its_metadata_records() {
    assert!(library_property(None, None, None, false).is_empty());
    assert_eq!(
        show(&library_property(Some("g"), Some("s"), Some("f"), false)),
        ["Getter g pinned", "Setter s pinned", "Field f pinned"]
    );
    assert_eq!(
        show(&library_property(None, Some("s"), None, true)),
        ["Setter s static pinned"]
    );
}

#[test]
fn mangling_adds_the_hash_before_the_module() {
    let plain = || function_names(&function("fun f() {}"), Container::Class).remove(0);
    for (hash, module, name, suffix) in [
        (None, None, "f", ""),
        (None, Some(""), "f", ""),
        (None, Some("core"), "f$core", "$core"),
        (Some("abc"), None, "f-abc", "-abc"),
        (Some("abc"), Some("core"), "f-abc$core", "-abc$core"),
    ] {
        let mut jvm = plain();
        mangle(&mut jvm, hash, module);
        assert_eq!((jvm.name.as_str(), jvm.suffix.as_str()), (name, suffix));
    }
    let mut pinned =
        function_names(&function("@JvmName(\"g\") fun f() {}"), Container::Class).remove(0);
    let before = pinned.clone();
    mangle(&mut pinned, Some("abc"), Some("core"));
    assert_eq!(pinned, before, "a written name replaces both");
}

#[test]
fn only_an_internal_member_has_a_module_suffix() {
    let suffix = |module, container, visibility, published| {
        internal_module_suffix(module, container, visibility, published)
    };
    for container in CONTAINERS {
        let expected = (container != Container::TopLevel).then_some("core");
        assert_eq!(
            suffix(Some("core"), container, Visibility::Internal, false),
            expected,
            "{container:?}"
        );
        assert_eq!(
            suffix(Some("core"), container, Visibility::Internal, true),
            None
        );
        assert_eq!(
            suffix(Some(""), container, Visibility::Internal, false),
            None
        );
        assert_eq!(suffix(None, container, Visibility::Internal, false), None);
        for visibility in [
            Visibility::Public,
            Visibility::Protected,
            Visibility::Private,
            Visibility::PackagePrivate,
        ] {
            assert_eq!(suffix(Some("core"), container, visibility, false), None);
        }
    }
}

#[test]
fn a_module_name_keeps_letters_and_ascii_digits() {
    for (module, name) in [
        ("core", "core"),
        ("core-api.main", "core_api_main"),
        ("9 a", "9_a"),
        ("é中ǅʰ", "é中ǅʰ"),
        ("²٢Ⅳ", "___"),
        ("x\u{301}", "x_"),
        ("a$b", "a_b"),
        ("", ""),
    ] {
        assert_eq!(normalize_module_name(module), name, "{module}");
    }
}

#[test]
fn accessor_names_put_the_first_ascii_letter_in_upper_case() {
    for (name, getter, setter) in [
        ("a", "getA", "setA"),
        ("aB", "getAB", "setAB"),
        ("URL", "getURL", "setURL"),
        ("_a", "get_a", "set_a"),
        ("is", "getIs", "setIs"),
        ("issue", "getIssue", "setIssue"),
        ("isA", "isA", "setA"),
        ("is1", "is1", "set1"),
        ("is_a", "is_a", "set_a"),
        ("isé", "isé", "seté"),
        // Only an ASCII letter changes its case.
        ("éa", "getéa", "setéa"),
        ("", "get", "set"),
    ] {
        assert_eq!(getter_name(name), getter, "{name}");
        assert_eq!(setter_name(name), setter, "{name}");
    }
}

#[test]
fn a_java_getter_names_the_property_that_has_it() {
    for (method, name) in [
        ("getName", Some("name")),
        ("getA", Some("a")),
        ("getURL", Some("url")),
        ("getURLs", Some("urLs")),
        ("getHTMLText", Some("htmlText")),
        ("getX1", Some("x1")),
        ("get1", Some("1")),
        ("get_a", Some("_a")),
        ("getÉa", Some("Éa")),
        ("isOpen", Some("isOpen")),
        ("is1", Some("is1")),
        ("get", None),
        ("is", None),
        ("getaway", None),
        ("issue", None),
        ("setName", None),
        ("name", None),
        ("", None),
    ] {
        let found = kotlin_property_of_java_getter(method);
        assert_eq!(found.as_deref(), name, "{method}");
        let setter = setter_of_java_getter(method);
        let rest = name.map(|_| method.trim_start_matches("get").trim_start_matches("is"));
        assert_eq!(setter, rest.map(|rest| format!("set{rest}")), "{method}");
    }
}

#[test]
fn a_java_setter_names_both_properties_it_can_be_for() {
    for (method, names) in [
        ("setName", vec!["name", "isName"]),
        ("setURL", vec!["url", "isURL"]),
        ("set1", vec!["1", "is1"]),
        ("set", vec![]),
        ("settle", vec![]),
        ("getName", vec![]),
    ] {
        assert_eq!(kotlin_properties_of_java_setter(method), names, "{method}");
    }
    // The accessors of a Kotlin property lead back to it.
    for name in ["name", "isOpen", "x1", "_a", "is1"] {
        let getter = getter_name(name);
        assert_eq!(
            kotlin_property_of_java_getter(&getter).as_deref(),
            Some(name)
        );
        assert_eq!(setter_of_java_getter(&getter), Some(setter_name(name)));
        let named = kotlin_properties_of_java_setter(&setter_name(name));
        assert!(named.iter().any(|found| found == name), "{name}: {named:?}");
    }
}
