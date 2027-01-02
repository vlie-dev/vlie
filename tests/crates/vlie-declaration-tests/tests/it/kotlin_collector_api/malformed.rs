// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the collector keeps of a declaration that isn't finished. The part
//! that is written stays, and the declarations after it aren't lost.

use vlie_item_tree::Item;

use super::generated::ids_name_their_nodes;
use super::{annotations_text, class, function, items, property, tree, ty};

/// The items of `text`, whose ids are checked too.
fn kept(text: &str) -> String {
    ids_name_their_nodes(text);
    items(&tree(text))
}

#[test]
fn a_class_keeps_the_parts_it_has() {
    for (text, found) in [
        ("class", "Class <none> {}"),
        ("object", "Object <none> {}"),
        ("interface", "Interface <none> {}"),
        ("class C {", "Class C {}"),
        ("class C { fun f() {}", "Class C {fun f()}"),
        ("class C(", "Class C {constructor()}"),
        ("class C(val", "Class C {constructor(: <error>); val }"),
        ("class C(val x", "Class C {constructor(x: <error>); val x}"),
        (
            "class C(val x:\nclass D",
            "Class C {constructor(x: <error>); val x}; Class D {}",
        ),
        ("class C :\nclass D", "Class C {}; Class D {}"),
        ("class C<\nclass D", "Class C {}; Class D {}"),
        (
            "class C { class\n fun f() {} }",
            "Class C {Class <none> {}; fun f()}",
        ),
    ] {
        assert_eq!(kept(text), found, "{text:?}");
    }
}

#[test]
fn a_supertype_list_skips_what_names_no_type() {
    for (written, first, rest) in [
        (" : ", None, 0),
        (" : ,", None, 0),
        (" : A,", Some("A"), 0),
        (" : A, , B", Some("A"), 1),
        (" : by x", Some("by"), 0),
    ] {
        let item = class(&format!("class C{written} {{}}"));
        let found = item.superclass.as_ref().map(ty);
        assert_eq!(found.as_deref(), first, "{written:?}");
        assert_eq!(item.interfaces.len(), rest, "{written:?}");
    }
}

#[test]
fn a_function_keeps_the_parts_it_has() {
    for (text, found) in [
        ("fun f", "fun f()"),
        ("fun f(", "fun f()"),
        ("fun f(a", "fun f(a: <error>)"),
        ("fun f(a:", "fun f(a: <error>)"),
        ("fun f(a: Int", "fun f(a: Int)"),
        ("fun f(a: Int,", "fun f(a: Int)"),
        ("fun f():", "fun f()"),
        // kotlinc reads a result type without a parameter list too.
        ("fun f: Int", "fun f(): Int"),
        ("fun f() {", "fun f()"),
        ("fun f(a: Int\nfun g() {}", "fun f(a: Int); fun g()"),
        ("fun f() { val x = \nfun g() {}", "fun f()"),
    ] {
        assert_eq!(kept(text), found, "{text:?}");
    }
    assert!(function("fun f() {").has_body);
    let f = function("fun f() =");
    assert!(f.has_body && f.has_expression_body);
    assert_eq!(function("fun .f() {}").receiver_type, None);
}

#[test]
fn a_property_keeps_the_parts_it_has() {
    for (text, found) in [
        ("val", "val "),
        ("val p", "val p"),
        ("val p:", "val p"),
        ("val p =", "val p"),
        ("val p: = 1", "val p"),
        ("val p: List<", "val p: List<<error>>"),
        ("val p:\nval q = 1", "val p; val q"),
        ("val p by", "val p"),
        ("val p: Int get(", "val p: Int"),
        ("var p: Int\n set(", "var p: Int"),
    ] {
        assert_eq!(kept(text), found, "{text:?}");
    }
    assert!(property("val p =").has_initializer);
    assert!(property("val p by").has_delegate);
    assert!(property("val p: Int get(").has_getter);
}

#[test]
fn an_enum_class_keeps_its_entries() {
    let generated = "fun values(): kotlin.Array<E>; fun valueOf(value: kotlin.String): E; \
                     val entries: kotlin.enums.EnumEntries<E>";
    for (text, members) in [
        ("enum class E {", ""),
        ("enum class E { A, ", "A; "),
        ("enum class E { A B }", "A; B; "),
        ("enum class E { A(, B }", "A; "),
        ("enum class E { A { fun f() {}", "A {fun f()}; "),
        ("enum class E { A; fun }", "A; "),
    ] {
        let found = kept(text);
        let found = found.strip_suffix('}').unwrap();
        let found = found.strip_suffix(generated).unwrap_or(found);
        assert_eq!(found, format!("Enum E {{{members}"), "{text:?}");
    }
}

#[test]
fn a_type_alias_without_a_type_has_an_error_for_one() {
    for (text, found) in [
        ("typealias", "typealias  = <error>"),
        ("typealias A", "typealias A = <error>"),
        ("typealias A =", "typealias A = <error>"),
        (
            "typealias A =\nclass C",
            "typealias A = <error>; Class C {}",
        ),
    ] {
        assert_eq!(kept(text), found, "{text:?}");
    }
}

#[test]
fn an_unfinished_annotation_leaves_the_declaration() {
    for (written, found) in [
        ("@", ""),
        ("@[]", ""),
        ("@[A", "@A"),
        ("@A(", "@A"),
        ("@A(1", "@A(1)"),
        ("@A(1,) @B", "@A(1) @B"),
        ("@get:", ""),
        ("@A(x = ) @B", "@A(x = ?) @B"),
    ] {
        let text = format!("{written}\nval p = 1");
        ids_name_their_nodes(&text);
        let tree = tree(&text);
        let found_here = tree.items.iter().find_map(|item| match item {
            Item::Property(p) => Some(annotations_text(&p.annotations)),
            _ => None,
        });
        if let Some(found_here) = found_here {
            assert_eq!(found_here, found, "{text:?}");
        } else {
            // An open list takes the declaration into itself.
            assert!(written.contains(['[', '(']), "{text:?} lost the property");
        }
    }
}

#[test]
fn a_destructuring_declaration_takes_one_place() {
    // Only a script or a body can have one. It names no property, and the
    // declarations after it keep their own ids.
    let text = "val (a, b) = p\nclass C\nfun f() {}";
    ids_name_their_nodes(text);
    let tree = tree(text);
    let names: Vec<_> = tree
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Property(property) => Some(property.name.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(names, [""]);
    assert_eq!(tree.items.len(), 3);
}

#[test]
fn text_that_declares_nothing_has_no_item() {
    for text in [
        "",
        " \n\t",
        "// c",
        "/* open",
        "}",
        ")",
        "@",
        "1 + 2",
        "\"text",
        "é",
        "package",
        "import",
        "\u{feff}",
        "#!shebang",
    ] {
        assert!(tree(text).items.is_empty(), "{text:?}");
        ids_name_their_nodes(text);
    }
}

#[test]
fn nested_classes_are_read_to_any_depth() {
    let depth = 40;
    let text = format!("{}{}", "class C { ".repeat(depth), "}".repeat(depth));
    let found = kept(&text);
    assert_eq!(found.matches("Class C").count(), depth);
}
