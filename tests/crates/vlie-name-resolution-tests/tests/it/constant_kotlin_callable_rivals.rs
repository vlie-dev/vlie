// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The call applicability of values that compete with constant intrinsics.

use crate::constant_kotlin_resolution::assert_under;
use crate::constant_probe::{Kotlin, character, string};
use vlie_type_model::constant::Constant as C;

/// A property takes the call where its value does: by its function type, or
/// by an `invoke` of its class. An extension property takes the receiver and
/// its value the argument.
#[test]
fn a_property_of_a_value_that_can_be_called_hides_an_intrinsic() {
    let (upper, a) = (|| Some(string("A")), || Some(character('A')));
    let uppercase = " = \"a\".uppercase()";
    let (char_of, floor_div) = (" = Char(65)", " = 7.floorDiv(2)");
    let three = || Some(C::Int(3));
    assert_under(&[
        (
            "val String.uppercase: () -> String get() = { \"x\" }",
            uppercase,
            None,
        ),
        (
            "val String.uppercase: String get() = \"x\"",
            uppercase,
            upper(),
        ),
        (
            "val String.uppercase: (Int) -> String get() = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "val Int.uppercase: () -> String get() = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "val <T> T.uppercase: () -> String get() = { \"x\" }",
            uppercase,
            None,
        ),
        (
            "val <T : Number> T.uppercase: () -> String get() = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "val uppercase: String.() -> String = { \"x\" }",
            uppercase,
            None,
        ),
        (
            "val uppercase: (String.() -> String)? = null",
            uppercase,
            upper(),
        ),
        (
            "val uppercase: () -> String = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "val uppercase: (String) -> String = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "typealias F = String.() -> String\nval uppercase: F = { \"x\" }",
            uppercase,
            None,
        ),
        (
            "typealias F = String.() -> String\nval uppercase: F? = null",
            uppercase,
            upper(),
        ),
        (
            "typealias F = (String) -> String\nval uppercase: F = { \"x\" }",
            uppercase,
            upper(),
        ),
        (
            "typealias F = () -> Int\nfun Int.floorDiv(x: F): Int = 1",
            floor_div,
            three(),
        ),
        (
            "class I { operator fun invoke() = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            None,
        ),
        (
            "class I { operator fun invoke(x: Int) = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "class I { fun invoke() = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "open class Base { open operator fun invoke() = \"x\" }\nclass I : Base() { override fun invoke() = \"y\" }\nval String.uppercase: I get() = I()",
            uppercase,
            None,
        ),
        (
            "class I { private operator fun invoke() = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "class I { context(c: Int) operator fun invoke() = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "class I { operator fun invoke(x: Int = 1) = \"x\" }\nval String.uppercase: I get() = I()",
            uppercase,
            None,
        ),
        (
            "class I\noperator fun I.invoke(x: Int) = \"x\"\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "class I\noperator fun I.invoke() = \"x\"\nval String.uppercase: I get() = I()",
            uppercase,
            None,
        ),
        ("fun Char(x: Int): Char = 'x'", " = Char(code = 65)", a()),
        (
            "fun Char(x: String = \"\", code: Int): Char = 'x'",
            " = Char(code = 65)",
            None,
        ),
        (
            "fun Char(x: String, code: Int): Char = 'x'",
            " = Char(code = 65)",
            a(),
        ),
        (
            "class I\nval String.uppercase: I get() = I()",
            uppercase,
            upper(),
        ),
        (
            "class I { operator fun invoke() = \"x\" }\nval String.uppercase: I? get() = null",
            uppercase,
            upper(),
        ),
        (
            "class I\noperator fun I?.invoke() = \"x\"\nval String.uppercase: I? get() = null",
            uppercase,
            None,
        ),
        ("val Char: (Int) -> Char = { 'x' }", char_of, None),
        ("val Char: (Long) -> Char = { 'x' }", char_of, None),
        ("val Char: (String) -> Char = { 'x' }", char_of, a()),
        ("val Char: () -> Char = { 'x' }", char_of, a()),
        (
            "val Char: (Int, Int) -> Char = { a, b -> 'x' }",
            char_of,
            a(),
        ),
        ("val Char: Int.() -> Char = { 'x' }", char_of, None),
        ("val Int.Char: (Int) -> Char get() = { 'x' }", char_of, a()),
        (
            "class I { operator fun invoke(x: Int) = 'x' }\nval Char = I()",
            char_of,
            None,
        ),
        ("class I\nval Char: I = I()", char_of, a()),
        (
            "class I\noperator fun I.invoke(x: Int) = 'x'\nval Char: I = I()",
            char_of,
            None,
        ),
        (
            "operator fun String.invoke(x: Int) = 'x'\nconst val Char = \"s\"",
            char_of,
            None,
        ),
        (
            "operator fun String.invoke(x: Int) = 'x'\nconst val Char: String = \"s\"",
            char_of,
            None,
        ),
        (
            "operator fun String.invoke(x: Int) = 'x'\nconst val Char: Int = 1",
            char_of,
            a(),
        ),
        ("val floorDiv: Int.(Int) -> Int = { 1 }", floor_div, None),
        (
            "val floorDiv: Int.(String) -> Int = { 1 }",
            floor_div,
            three(),
        ),
        (
            "val Int.floorDiv: (Int) -> Int get() = { 1 }",
            floor_div,
            None,
        ),
        (
            "val Int.floorDiv: (String) -> Int get() = { 1 }",
            floor_div,
            three(),
        ),
        (
            "val Int.floorDiv: Int.() -> Int get() = { 1 }",
            floor_div,
            None,
        ),
    ]);
}

#[test]
fn java_invoke_rivals_take_only_compatible_arguments() {
    for (signature, expected) in [
        ("public char invoke(int x) { return 'x'; }", None),
        (
            "public char invoke(boolean x) { return 'x'; }",
            Some(character('A')),
        ),
        (
            "protected char invoke(int x) { return 'x'; }",
            Some(character('A')),
        ),
    ] {
        let java = format!("package p; public class I {{ {signature} }}");
        let probe = Kotlin {
            header: "import p.I\nval Char: I = I()",
            java: &[&java],
            ..Kotlin::default()
        };
        assert_eq!(probe.stored(&[" = Char(65)"]), [expected], "{signature}");
    }
}

#[test]
fn nullable_invoke_receivers_follow_type_parameter_bounds() {
    for (bound, expected) in [("", None), (" : Any?", None), (" : Any", Some(string("A")))] {
        let header = format!(
            "class I\nval String.uppercase: I? get() = null\noperator fun <T{bound}> T.invoke() = \"x\""
        );
        let probe = Kotlin {
            header: &header,
            ..Kotlin::default()
        };
        assert_eq!(
            probe.stored(&[" = \"a\".uppercase()"]),
            [expected],
            "{bound}"
        );
    }
}

#[test]
fn binary_java_invoke_rivals_take_only_compatible_arguments() {
    use crate::constant_probe::{add_library, const_val, kotlin_db};
    use vlie_core::KotlinVersion;

    for (class, expected) in [
        ("IntArg", None),
        ("VarargArg", None),
        ("BooleanArg", Some(character('A'))),
        ("ProtectedArg", Some(character('A'))),
    ] {
        let source = format!(
            "import lib.invoke.InvokeRivals.{class}\nval Char: {class} = {class}()\nconst val X = Char(65)"
        );
        let (mut db, file) = kotlin_db(&[&source], &[], KotlinVersion::V2_5, &[]);
        add_library(&mut db, &["java-invoke-rivals.jar"]);
        let map = vlie_name_resolution::file_import_map(db.db(), file);
        let ty = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(class));
        let owner = vlie_name_resolution::resolve_type_ref_to_id(db.db(), &map, &ty)
            .expect("import names a class file");
        assert_eq!(owner.origin(db.db()), vlie_salsa::DeclOrigin::Bytecode);
        let invoke =
            vlie_name_resolution::members_over_type_closure(db.db(), owner, "invoke", map.file);
        if class != "ProtectedArg" {
            assert_eq!(invoke.len(), 1, "{class}: {invoke:?}");
            let vlie_name_resolution::ResolvedName::Member { member_index, .. } = invoke[0] else {
                panic!("invoke method")
            };
            let decl = vlie_declaration_index::type_decl_from(db.db(), map.file, owner);
            assert_eq!(decl.member_param_type_refs(db.db(), member_index).len(), 1);
            assert!(
                vlie_name_resolution::resolve::member_shape::member_is_operator(
                    db.db(),
                    map.file,
                    owner,
                    member_index
                )
            );
        }
        assert_eq!(const_val(db.db(), file, "X"), expected, "{class}");
    }
}
