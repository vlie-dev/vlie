// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes, functions and members the collector reads from Kotlin source.

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    ClassItem, ClassKind, ImportItem, Item, MemberItem, Modifiers, Name, Visibility,
    class_item_from_node, kotlin_constructor_item_from_node, kotlin_object_literal_members,
    kotlin_primary_constructor_property_names, kotlin_property_item_from_node,
    method_item_from_node,
};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{
    class, class_text, constructors, function, items, list, method, outline, param, parse,
    property_text, script, signature, tree, ty,
};

/// The supertypes of `class`: the first, the rest, and those it delegates.
fn supertypes(class: &ClassItem) -> [String; 3] {
    [
        class.superclass.as_ref().map(ty).unwrap_or_default(),
        list(&class.interfaces, ty),
        list(&class.delegates, ty),
    ]
}

fn node(text: &str, kind: SyntaxKind) -> SyntaxNode {
    parse(text, ParseMode::Full)
        .descendants()
        .find(|node| node.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {text:?}"))
}

#[test]
fn each_declaration_has_its_kind() {
    for (text, kind) in [
        ("class C", ClassKind::Class),
        ("data class C(val x: Int)", ClassKind::Class),
        ("sealed class C", ClassKind::Class),
        ("value class C(val x: Int)", ClassKind::Class),
        ("interface C", ClassKind::Interface),
        ("fun interface C { fun f() }", ClassKind::Interface),
        ("sealed interface C", ClassKind::Interface),
        ("enum class C { A }", ClassKind::Enum),
        ("annotation class C", ClassKind::AnnotationDecl),
        ("object C", ClassKind::Object),
        ("data object C", ClassKind::Object),
    ] {
        let item = class(text);
        assert_eq!(item.kind, kind, "{text}");
        assert_eq!(item.name, Some(Name::new("C")), "{text}");
    }
    let item = class("@JvmInline value class C(val x: Int)");
    assert!(item.modifiers.is_value_class());
    let item = class("data object C { val x = 1 }");
    assert_eq!(item.modifiers, Modifiers::DATA);
    assert_eq!(outline(&item.members), "val x");
}

#[test]
fn a_companion_without_a_name_is_named_companion() {
    for (text, name) in [
        ("companion object", "Companion"),
        ("companion object { }", "Companion"),
        ("companion object : I", "Companion"),
        ("private companion object Named", "Named"),
        ("companion object `a b`", "a b"),
    ] {
        let item = class(&format!("class C {{ {text} }}"));
        let [MemberItem::Nested(companion)] = &item.members[..] else {
            panic!("{text}: {item:?}");
        };
        assert_eq!(companion.kind, ClassKind::CompanionObject, "{text}");
        assert!(companion.modifiers.is_companion(), "{text}");
        assert_eq!(companion.name, Some(Name::new(name)), "{text}");
    }
    let item = class("class C { object O }");
    assert_eq!(outline(&item.members), "Object O {}");
}

#[test]
fn supertypes_keep_their_order_and_their_delegates() {
    for (written, kept) in [
        ("", ["", "", ""]),
        (" : A", ["A", "", ""]),
        (" : A()", ["A", "", ""]),
        (" : A(1), B, c.D<E>", ["A", "B, c.D<E>", ""]),
        (" : B by b", ["B", "", "B"]),
        (
            " : A(), B by b, C, D<E> by d(1)",
            ["A", "B, C, D<E>", "B, D<E>"],
        ),
        (" : @X A", ["[@X] A", "", ""]),
        (" : (Int) -> Unit", ["(Int) -> Unit", "", ""]),
        // A class named `by` is no delegation.
        (" : by", ["by", "", ""]),
        (" : by()", ["by", "", ""]),
    ] {
        for text in [
            format!("class C{written}"),
            format!("object C{written}"),
            format!("class C<T>(x: Int){written} {{ fun f() {{}} }}"),
        ] {
            assert_eq!(supertypes(&class(&text)), kept, "{text}");
        }
    }
    let item = class("class C<T> : A<T>() where T : B");
    assert_eq!(supertypes(&item), ["A<T>", "", ""]);
}

#[test]
fn members_keep_their_source_order() {
    let item = class(
        "class C(val a: Int, b: Int, var c: Int) : B() {\n\
         init { println() }\n\
         val d = 1\n\
         constructor(x: String) : this(1, 2, 3) { val local = 1 }\n\
         fun e(y: Int) {}\n\
         class F { class G }\n\
         init { }\n\
         object H\n\
         interface I { fun j() }\n\
         typealias K = Int\n\
         companion object { const val L = 1 }\n\
         enum class M { N, O { val p = 1 } ; val q = 2 }\n}",
    );
    assert_eq!(
        outline(&item.members),
        "constructor(a: Int, b: Int, c: Int); val a: Int; var c: Int; init; val d; \
         constructor(x: String); fun e(y: Int); Class F {Class G {}}; init; Object H {}; \
         Interface I {fun j()}; typealias K = Int; CompanionObject Companion {val L}; \
         Enum M {N; O {val p}; val q; fun values(): kotlin.Array<M>; \
         fun valueOf(value: kotlin.String): M; val entries: kotlin.enums.EnumEntries<M>}"
    );
    let constructors: Vec<_> = constructors(&item)
        .iter()
        .map(|constructor| constructor.modifiers.contains(Modifiers::PRIMARY))
        .collect();
    assert_eq!(constructors, [true, false]);
}

#[test]
fn a_constructor_parameter_declares_a_property_with_val_or_var() {
    let item = class(
        "class C(val a: Int = 1, private var b: String, c: Int, \
         override val d: Int, vararg val e: String, `val`: Int)",
    );
    let [primary] = constructors(&item)[..] else {
        panic!("{item:?}");
    };
    assert_eq!(
        list(&primary.params, param),
        "a: Int = ..., b: String, c: Int, d: Int, e: String, val: Int"
    );
    assert_eq!(primary.params[4].modifiers, Modifiers::VARARG);
    let properties: Vec<_> = item
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::Property(property) => Some(property),
            _ => None,
        })
        .collect();
    assert_eq!(
        list(&properties, |property| property_text(property)),
        "val a: Int, var b: String, val d: Int, val e: kotlin.Array<out String>"
    );
    for property in properties {
        assert!(property.has_initializer, "the argument is its value");
        assert!(!property.has_getter && !property.has_delegate);
        assert_eq!(property.has_setter, property.is_var);
        assert!(property.accessors.is_empty());
        assert_eq!(property.setter_visibility, None);
    }
    assert_eq!(item.members.len(), 5);
}

#[test]
fn a_vararg_property_has_an_array_type() {
    for name in [
        "Boolean", "Byte", "Short", "Int", "Long", "Float", "Double", "Char", "UByte", "UShort",
        "UInt", "ULong",
    ] {
        for written in [name.to_owned(), format!("kotlin.{name}")] {
            let item = class(&format!("class C(vararg val x: {written})"));
            assert_eq!(
                outline(&item.members[1..]),
                format!("val x: kotlin.{name}Array")
            );
        }
        let item = class(&format!("class C(vararg val x: {name}?)"));
        assert_eq!(
            outline(&item.members[1..]),
            format!("val x: kotlin.Array<out {name}?>")
        );
    }
    for (written, kept) in [
        ("String", "kotlin.Array<out String>"),
        ("a.Int", "kotlin.Array<out a.Int>"),
        ("List<Int>", "kotlin.Array<out List<Int>>"),
        ("() -> Unit", "kotlin.Array<out () -> Unit>"),
        // An annotation on the element leaves its class as it is.
        ("@A Int", "kotlin.IntArray"),
        ("@A String", "kotlin.Array<out [@A] String>"),
    ] {
        let item = class(&format!("class C(vararg val x: {written})"));
        assert_eq!(outline(&item.members[1..]), format!("val x: {kept}"));
        // A plain parameter keeps the type of one argument.
        let item = class(&format!("class C(vararg x: {written})"));
        assert_eq!(
            outline(&item.members),
            format!("constructor(x: {})", {
                let p = super::property(&format!("val p: {written}"));
                ty(p.type_ref.as_ref().unwrap())
            })
        );
    }
}

#[test]
fn a_function_keeps_its_signature_and_body_form() {
    for (text, kept, has_body, expression) in [
        ("fun f() {}", "fun f()", true, false),
        ("fun f()", "fun f()", false, false),
        ("fun f() = 1", "fun f()", true, true),
        ("fun f(): Int = 1", "fun f(): Int", true, true),
        ("fun f(): Int { return 1 }", "fun f(): Int", true, false),
        (
            "fun f(a: Int = 1, vararg b: String, c: () -> Unit = {}) {}",
            "fun f(a: Int = ..., b: String, c: () -> Unit = ...)",
            true,
            false,
        ),
        ("fun f(a: Int,) {}", "fun f(a: Int)", true, false),
        ("fun `a b`(`in`: Int) {}", "fun a b(in: Int)", true, false),
    ] {
        let f = function(text);
        assert_eq!(signature(&f), kept, "{text}");
        assert_eq!((f.has_body, f.has_expression_body), (has_body, expression));
        assert_eq!(f.receiver_type, None, "{text}");
        assert!(f.context_params.is_empty() && f.throws.is_empty());
    }
}

#[test]
fn an_extension_keeps_its_receiver_apart_from_its_result() {
    for (text, receiver, result) in [
        ("fun Int.f() {}", "Int", None),
        ("fun a.B<C>.f(): D = x", "a.B<C>", Some("D")),
        ("fun Int?.f(): Int? = x", "Int?", Some("Int?")),
        ("fun (() -> Unit).f() {}", "() -> Unit", None),
        ("fun <T> T.f(): T = this", "T", Some("T")),
        ("fun (T & Any).f() {}", "(T & Any)", None),
    ] {
        let f = function(text);
        assert_eq!(f.name.as_str(), "f", "{text}");
        assert_eq!(ty(f.receiver_type.as_ref().unwrap()), receiver, "{text}");
        assert_eq!(f.return_type.as_ref().map(ty).as_deref(), result, "{text}");
    }
}

#[test]
fn context_parameters_are_those_with_a_name() {
    for (clause, kept) in [
        ("context(a: A)", "a: A"),
        ("context(a: A, `b c`: B<C>?)", "a: A, b c: B<C>?"),
        ("context(_: A)", "_: A"),
        ("context(a: () -> Unit,)", "a: () -> Unit"),
        // The older form names only a type, which isn't a parameter.
        ("context(A)", ""),
        ("context(A, b: B)", "b: B"),
        ("context(a.b.A<C>)", ""),
        ("context(a: )", "a: <error>"),
        ("context()", ""),
    ] {
        let f = function(&format!("{clause} fun f(x: Int) {{}}"));
        assert_eq!(list(&f.context_params, param), kept, "{clause}");
        assert_eq!(list(&f.params, param), "x: Int", "{clause}");
        let p = super::property(&format!("{clause} val p: Int get() = 1"));
        assert_eq!(list(&p.context_params, param), kept, "{clause}");
    }
}

#[test]
fn an_interfaces_function_without_a_body_is_abstract() {
    let item = class("interface I { fun a(); fun b() {}; fun c() = 1; val d: Int }");
    for (name, is_abstract) in [("a", true), ("b", false), ("c", false)] {
        let modifiers = method(&item, name).modifiers;
        assert_eq!(
            modifiers.contains(Modifiers::ABSTRACT),
            is_abstract,
            "{name}"
        );
    }
    for owner in ["abstract class C", "object C", "expect class C"] {
        let item = class(&format!("{owner} {{ fun a() }}"));
        let modifiers = method(&item, "a").modifiers;
        assert!(!modifiers.contains(Modifiers::ABSTRACT), "{owner}");
    }
}

#[test]
fn an_enum_entry_has_the_members_of_its_body() {
    let item = class(
        "enum class E(val x: Int) { A, B(1), C { override fun f() = 1; val y = 2; class N }, \
         D(2) { }; abstract fun f(): Int }",
    );
    let entries: Vec<_> = item
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::EnumConstant(entry) => Some((
                entry.name.as_str(),
                entry.has_body,
                outline(&entry.body_members),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("A", false, String::new()),
            ("B", false, String::new()),
            ("C", true, "fun f(); val y; Class N {}".to_owned()),
            ("D", true, String::new()),
        ]
    );
    assert!(item.is_implicitly_sealed_enum());
    assert!(!class("enum class E { A, B(1) }").is_implicitly_sealed_enum());
}

#[test]
fn a_type_alias_keeps_its_parameters() {
    let tree = tree("private typealias M<K, V> = Map<K, List<V>>\ntypealias F = () -> Unit");
    assert_eq!(
        items(&tree),
        "typealias M = Map<K, List<V>>; typealias F = () -> Unit"
    );
    let Item::TypeAlias(alias) = &tree.items[0] else {
        panic!("{tree:?}");
    };
    assert_eq!(alias.visibility, Visibility::Private);
    assert_eq!(list(&alias.type_params, super::type_param), "K, V");
}

#[test]
fn a_file_keeps_its_package_and_imports() {
    let named = |path: &[&str], alias: Option<&str>| ImportItem::Named {
        path: path.iter().copied().map(Name::new).collect(),
        alias: alias.map(Name::new),
    };
    let star = |path: &[&str]| ImportItem::Star {
        path: path.iter().copied().map(Name::new).collect(),
    };
    let text = "package a.`in`.b\nimport c.D\nimport c.D as E\nimport c.*\n\
                import `x y`.`Z`;import A\nclass C";
    for tree in [tree(text), script(text)] {
        let package: Vec<_> = tree.package.iter().flat_map(|p| p.segments()).collect();
        assert_eq!(
            package,
            [&Name::new("a"), &Name::new("in"), &Name::new("b")]
        );
        assert_eq!(
            tree.imports[..],
            [
                named(&["c", "D"], None),
                named(&["c", "D"], Some("E")),
                star(&["c"]),
                named(&["x y", "Z"], None),
                named(&["A"], None),
            ]
        );
    }
    let none = tree("class C");
    assert_eq!(none.package, None);
    assert!(none.imports.is_empty());
}

#[test]
fn a_script_declares_what_stands_between_its_statements() {
    let text = "#!/usr/bin/env kotlin\n@file:A\nimport a.B\nval x = 1\nprintln(x)\n\
                fun f() = x\nclass C { val y = 2 }\nx.let { val inner = it }\nf()\nobject O";
    let tree = script(text);
    assert_eq!(items(&tree), "val x; fun f(); Class C {val y}; Object O {}");
    assert_eq!((tree.imports.len(), tree.file_annotations.len()), (1, 1));
}

#[test]
fn a_local_declaration_reads_as_a_member_does() {
    let file = FileId::new(7);
    let text = "fun outer() {\n\
                class L(val x: Int) : B() { fun g() {} constructor() : this(1) }\n\
                val o = object : I { val y = 1; fun h(): Int = 2; init {} }\n\
                object P\n fun inner(z: Int): Int = z\n val <T> T.q: Int by d }";
    let item = class_item_from_node(
        file,
        &node(text, SyntaxKind::KT_CLASS_DECL),
        Language::Kotlin,
    )
    .unwrap();
    assert_eq!(
        class_text(&item),
        "Class L {constructor(x: Int); val x: Int; fun g(); constructor()}"
    );
    let constructor =
        kotlin_constructor_item_from_node(file, &node(text, SyntaxKind::KT_SECONDARY_CONSTRUCTOR))
            .unwrap();
    assert!(constructor.params.is_empty());

    let body = parse(text, ParseMode::Full)
        .descendants()
        .find(|node| {
            node.kind() == SyntaxKind::KT_CLASS_BODY && node.text().to_string().contains("fun h")
        })
        .unwrap();
    let members = kotlin_object_literal_members(file, &body);
    assert_eq!(outline(&members), "val y; fun h(): Int; init");

    let function = node("fun inner(z: Int): Int = z", SyntaxKind::KT_FUN_DECL);
    for language in [Language::Kotlin, Language::KotlinScript] {
        let item = method_item_from_node(file, &function, language).unwrap();
        assert_eq!(signature(&item), "fun inner(z: Int): Int");
    }
    let p = kotlin_property_item_from_node(
        file,
        &node("val <T> T.q: Int by d", SyntaxKind::KT_PROPERTY_DECL),
    )
    .unwrap();
    assert_eq!(property_text(&p), "val q: Int");
    assert!(p.has_delegate);
}

#[test]
fn a_node_of_another_kind_declares_nothing() {
    let file = FileId::new(0);
    let text = "class C(val x: Int) { constructor() : this(1); fun f() {}; val p = 1 }";
    let class = node(text, SyntaxKind::KT_CLASS_DECL);
    let function = node(text, SyntaxKind::KT_FUN_DECL);
    assert_eq!(kotlin_constructor_item_from_node(file, &class), None);
    assert_eq!(kotlin_property_item_from_node(file, &function), None);
    assert_eq!(method_item_from_node(file, &class, Language::Kotlin), None);
    assert_eq!(
        method_item_from_node(file, &function, Language::Scala),
        None
    );
    assert_eq!(
        class_item_from_node(file, &function, Language::Kotlin),
        None
    );
    assert!(kotlin_object_literal_members(file, &function).is_empty());
    assert!(kotlin_primary_constructor_property_names(&function).is_empty());
}

#[test]
fn the_names_of_constructor_properties_match_their_members() {
    for (text, names) in [
        (
            "class C(val a: Int, b: Int, var `c d`: Int)",
            &["a", "c d"][..],
        ),
        ("class C(val : Int, val b: Int)", &["", "b"]),
        ("class C(a: Int)", &[]),
        ("class C()", &[]),
        ("class C", &[]),
        ("class C { val a = 1 }", &[]),
    ] {
        let found =
            kotlin_primary_constructor_property_names(&node(text, SyntaxKind::KT_CLASS_DECL));
        let found: Vec<_> = found.iter().map(Name::as_str).collect();
        assert_eq!(found, names, "{text}");
    }
}
