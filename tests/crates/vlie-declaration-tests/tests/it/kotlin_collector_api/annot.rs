// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The annotations of a Kotlin declaration and of a type: their names, their
//! use-site targets, and what the tree keeps of their arguments.

use vlie_item_tree::{Item, MemberItem};

use super::{
    annotations_text, class, constructors, function, method, property, script, tree, ty, type_param,
};

/// The annotations of the property declared after `written`.
fn on_property(written: &str) -> String {
    annotations_text(&property(&format!("{written} val p = 1")).annotations)
}

/// What the tree keeps of the one argument `written`.
fn argument(written: &str) -> String {
    let text = on_property(&format!("@A({written})"));
    text.strip_prefix("@A(")
        .and_then(|text| text.strip_suffix(')'))
        .unwrap_or_else(|| panic!("no argument in {text}"))
        .to_owned()
}

#[test]
fn an_annotation_keeps_its_written_name() {
    for (written, kept) in [
        ("@A", "@A"),
        ("@a.b.A", "@a.b.A"),
        ("@`in`.`A B`", "@in.A B"),
        ("@A()", "@A"),
        ("@A<String>(1)", "@A(1)"),
        ("@A @B(1) @c.C", "@A @B(1) @c.C"),
        ("@A /* why */ @B // end\n", "@A @B"),
        ("@[A]", "@A"),
        ("@[A b.B(1) C]", "@A @b.B(1) @C"),
        ("@[A B] @C", "@A @B @C"),
        ("private @A const @B", "@A @B"),
    ] {
        assert_eq!(on_property(written), kept, "{written}");
    }
}

#[test]
fn every_annotation_of_a_group_has_the_groups_target() {
    for target in [
        "field", "property", "get", "set", "setparam", "delegate", "param", "receiver", "all",
    ] {
        assert_eq!(
            on_property(&format!("@{target}:A(1)")),
            format!("@{target}:A(1)")
        );
        assert_eq!(
            on_property(&format!("@{target}:[A b.B(X)] @C")),
            format!("@{target}:A @{target}:b.B(.X) @C")
        );
    }
    assert_eq!(on_property("@get : A"), "@get:A", "spaces at the colon");
    assert_eq!(on_property("@get"), "@get", "a class with a target's name");
}

#[test]
fn a_files_annotations_are_those_with_the_target_file() {
    for (text, kept) in [
        ("@file:JvmName(\"Z\")\npackage p", "@file:JvmName(\"Z\")"),
        (
            "@file:[JvmName(\"Z\") a.Suppress(\"x\", \"y\")]\n@file:B\nval p = 1",
            "@file:JvmName(\"Z\") @file:a.Suppress(\"x\", \"y\") @file:B",
        ),
        ("@B class C", ""),
        // An annotation with nothing after it is none of the file's.
        ("@B", ""),
        ("@get:[B C(1)]", ""),
        ("class C\n@B(1)\n", ""),
        ("", ""),
    ] {
        assert_eq!(annotations_text(&tree(text).file_annotations), kept);
        assert_eq!(annotations_text(&script(text).file_annotations), kept);
    }
}

#[test]
fn each_declaration_has_the_annotations_written_on_it() {
    let declared = |text: &str| match &tree(text).items[0] {
        Item::Class(item) => annotations_text(&item.annotations),
        Item::Function(item) => annotations_text(&item.annotations),
        Item::Property(item) => annotations_text(&item.annotations),
        Item::TypeAlias(item) => annotations_text(&item.annotations),
        Item::Module(_) => panic!("{text}"),
    };
    for declaration in [
        "class C",
        "interface I",
        "annotation class N",
        "object O",
        "fun f() {}",
        "val p = 1",
        "typealias T = Int",
    ] {
        assert_eq!(declared(&format!("@A(1) {declaration}")), "@A(1)");
        assert_eq!(declared(declaration), "");
        assert_eq!(declared(&format!("@A {declaration}\n@B class Next")), "@A");
    }
}

#[test]
fn each_part_of_a_declaration_has_its_own_annotations() {
    let item = class(
        "@A class C @B constructor(@D x: Int) { @E constructor() : this(1)\n\
         @F fun <@G T> f(@H y: Int) {} }",
    );
    assert_eq!(annotations_text(&item.annotations), "@A");
    let [primary, secondary] = constructors(&item)[..] else {
        panic!("{item:?}");
    };
    assert_eq!(annotations_text(&primary.annotations), "@B");
    assert_eq!(annotations_text(&primary.params[0].annotations), "@D");
    assert_eq!(annotations_text(&secondary.annotations), "@E");
    let f = method(&item, "f");
    assert_eq!(annotations_text(&f.annotations), "@F");
    assert_eq!(type_param(&f.type_params[0]), "[@G] T");
    assert_eq!(annotations_text(&f.params[0].annotations), "@H");

    let item = class("enum class E { @A X, @B(1) Y { @D fun f() {} } }");
    let entries: Vec<_> = item
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::EnumConstant(entry) => Some(annotations_text(&entry.annotations)),
            _ => None,
        })
        .collect();
    assert_eq!(entries, ["@A", "@B(1)"]);

    let p = property("@A var p: Int = 1\n @B get() = field\n @C @D set(@E value) {}");
    let accessors: Vec<_> = p
        .accessors
        .iter()
        .map(|accessor| annotations_text(&accessor.annotations))
        .collect();
    assert_eq!(annotations_text(&p.annotations), "@A");
    assert_eq!(accessors, ["@B", "@C @D"]);
}

#[test]
fn a_constructor_property_shares_its_annotations_by_target() {
    // Without a target an annotation can be the parameter's or the property's,
    // which its own declaration decides.
    for (written, parameter, member) in [
        ("@A", "@A", "@A"),
        ("@param:A", "@param:A", ""),
        ("@all:A", "@all:A", "@all:A"),
        ("@property:A", "", "@property:A"),
        ("@field:A", "", "@field:A"),
        ("@get:A", "", "@get:A"),
        ("@set:A", "", "@set:A"),
        ("@setparam:A", "", "@setparam:A"),
        ("@param:[A B] @get:C", "@param:A @param:B", "@get:C"),
    ] {
        let item = class(&format!("class C({written} var x: Int, {written} y: Int)"));
        let [MemberItem::Constructor(primary), MemberItem::Property(x)] = &item.members[..] else {
            panic!("{item:?}");
        };
        assert_eq!(annotations_text(&primary.params[0].annotations), parameter);
        assert_eq!(annotations_text(&x.annotations), member, "{written}");
    }
}

#[test]
fn an_argument_keeps_the_value_it_spells() {
    for (written, kept) in [
        // Booleans and numbers, with their sign and suffix.
        ("true", "true"),
        ("false", "false"),
        ("1", "1"),
        ("-1", "-1"),
        ("+1", "+1"),
        ("- 1", "-1"),
        ("0xFFu", "0xFFu"),
        ("0b11L", "0b11L"),
        ("1_000", "1_000"),
        ("-1.5e3", "-1.5e3"),
        ("2f", "2f"),
        // Names.
        ("X", ".X"),
        ("E.X", ".X"),
        ("a.b.E.`is`", ".is"),
        // Class literals, without the type arguments of a generic one.
        ("C::class", "C::class"),
        ("a.b.C::class", "a.b.C::class"),
        ("`C D`::class", "C D::class"),
        ("Array<String>::class", "Array::class"),
        ("kotlin.Array<Array<a.C>>::class", "kotlin.Array::class"),
        // Annotations.
        ("B(1)", "@B(1)"),
        ("a.b.B(x = E.X)", "@a.b.B(x = .X)"),
        ("B()", "@B"),
        ("B(C(D(1)))", "@B(@C(@D(1)))"),
        // Values the tree doesn't keep.
        ("1 + 2", "?"),
        ("-X", "?"),
        ("!true", "?"),
        ("(X)", "?"),
        ("A + B", "?"),
        ("null", "?"),
        ("'c'", "?"),
        ("C::name", "?"),
        ("a.b().c", "?"),
        ("\"$x\"", "?"),
        ("\"a${1}\"", "?"),
    ] {
        assert_eq!(argument(written), kept, "{written}");
        assert_eq!(
            argument(&format!("value = {written}")),
            format!("value = {kept}"),
            "a named {written}"
        );
    }
}

#[test]
fn arguments_keep_their_order_and_names() {
    assert_eq!(
        argument("1, \"x\", level = L.HIDDEN, `in` = B(1)"),
        "1, \"x\", level = .HIDDEN, in = @B(1)"
    );
    // An unfinished argument is unknown, and keeps the places of the rest.
    assert_eq!(argument("level = , x = 1"), "level = ?, x = 1");
    assert_eq!(argument("level = "), "level = ?");
    // An equality isn't a named argument.
    assert_eq!(argument("x == 1"), "?");
}

#[test]
fn an_array_keeps_each_element() {
    for (written, kept) in [
        ("[]", "[]"),
        ("[1, -2]", "[1, -2]"),
        ("[\"a\", \"b\",]", "[\"a\", \"b\"]"),
        ("[C::class, Array<C>::class]", "[C::class, Array::class]"),
        ("[B(1), B([2])]", "[@B(1), @B([2])]"),
        ("emptyArray()", "[]"),
        ("emptyArray<String>()", "[]"),
        ("arrayOf<String>(\"a\")", "[\"a\"]"),
        ("kotlin.arrayOf(E.X, E.Y)", "[.X, .Y]"),
        ("arrayOf(arrayOf(1), [2])", "[[1], [2]]"),
        // `*` passes the elements of an array.
        ("*arrayOf(\"a\")", "[\"a\"]"),
        ("*[\"a\"]", "[\"a\"]"),
        // Another call is an annotation's.
        ("listOf(1)", "@listOf(1)"),
        ("arrayOfNulls(1)", "@arrayOfNulls(1)"),
    ] {
        assert_eq!(argument(written), kept, "{written}");
    }
    for element in [
        "boolean", "byte", "char", "short", "int", "long", "float", "double", "ubyte", "ushort",
        "uint", "ulong",
    ] {
        assert_eq!(argument(&format!("{element}ArrayOf(1, 2)")), "[1, 2]");
    }
}

#[test]
fn a_type_has_the_annotations_before_it() {
    for (written, kept) in [
        ("@A Int", "[@A] Int"),
        ("@a.b.A Int", "[@a.b.A] Int"),
        ("@A(1) Int", "[@A(1)] Int"),
        ("@A @B Int", "[@A @B] Int"),
        ("@[A] Int", "[@A] Int"),
        ("@[A k.B(1)] Int", "[@A @k.B(1)] Int"),
        ("@[A(1) B a.b.C] Int", "[@A(1) @B @a.b.C] Int"),
        ("@A Int?", "[@A] Int?"),
        ("@A (() -> Unit)", "[@A] () -> Unit"),
        ("List<@A Int>", "List<[@A] Int>"),
        // A projection has no annotations, so they are its type's.
        ("List<out @A(1) @B Int>", "List<out [@A(1) @B] Int>"),
        ("Map<in @A K, out V>", "Map<in [@A] K, out V>"),
        ("Map<@[A B] K, V>", "Map<[@A @B] K, V>"),
        ("(@A Int) -> @B Int", "([@A] Int) -> [@B] Int"),
        // A target has no place on a type, and isn't an annotation's name.
        ("@field:A Int", "[@field:A] Int"),
        ("@field:[A b.B] Int", "[@field:A @field:b.B] Int"),
        ("Int", "Int"),
    ] {
        let p = property(&format!("@P val p: {written}"));
        assert_eq!(ty(p.type_ref.as_ref().unwrap()), kept, "{written}");
        assert_eq!(annotations_text(&p.annotations), "@P", "{written}");
    }
}

#[test]
fn a_receiver_type_has_the_annotations_before_it() {
    for (written, kept) in [
        ("fun T.f() {}", "T"),
        ("@P fun T.f() {}", "T"),
        ("fun @A T.f() {}", "[@A] T"),
        ("fun (@A T).f() {}", "[@A] T"),
        ("fun @A(1) @b.B T.f() {}", "[@A(1) @b.B] T"),
        ("fun @[A B] T.f() {}", "[@A @B] T"),
        ("fun <T> @A T.f() {}", "[@A] T"),
        // The target `receiver` names the parameter and not its type.
        ("fun @receiver:A T.f() {}", "T"),
        ("fun @receiver:A @B T.f() {}", "[@B] T"),
    ] {
        let receiver = function(written).receiver_type.unwrap();
        assert_eq!(ty(&receiver), kept, "{written}");
    }
    let p = property("@P val <T> @A List<T>.p: @B Int get() = 1");
    assert_eq!(ty(p.receiver_type.as_ref().unwrap()), "[@A] List<T>");
    assert_eq!(ty(p.type_ref.as_ref().unwrap()), "[@B] Int");
    assert_eq!(annotations_text(&p.annotations), "@P");
}
