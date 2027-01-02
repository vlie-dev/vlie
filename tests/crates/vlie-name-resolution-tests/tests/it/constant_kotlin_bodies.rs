// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constants a Kotlin function body reads, where local declarations and
//! implicit receivers go before those of the file, and the defaults of
//! parameters in the type the parameter has.

use vlie_core::KotlinVersion;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_item_tree::{Item, TypeRef, queries::item_tree};
use vlie_name_resolution::constant::{kotlin_constant_value, kotlin_default_value};
use vlie_type_model::constant::{Constant as C, UnsignedConstant as U};

use crate::constant_probe::{character, initializer, kotlin_db, property, string};

/// The value of the local `v` of the last function of a file that is `text`.
fn in_function(text: &str) -> Option<C> {
    let (db, file) = kotlin_db(&[text], &[], KotlinVersion::V2_5, &[]);
    let db = db.db();
    let index = item_tree(db, file)
        .items
        .iter()
        .rposition(|item| matches!(item, Item::Function(_)))
        .expect("a function");
    let loc = ItemLoc::top_level(u32::try_from(index).unwrap());
    let func = FunctionLoc::of_member(db, file.file_id(db), loc, 0);
    let value = initializer(&function_body(db, func).body, "v");
    kotlin_constant_value(db, func, value)
}

#[test]
fn a_function_reads_the_constants_of_its_file() {
    for (text, expected) in [
        (
            "const val A = 1\nfun f() { val v = A + 1 }",
            Some(C::Int(2)),
        ),
        ("fun f() { val v = 1 + 2 * 3 }", Some(C::Int(7))),
        ("fun f() { val v = \"a\".uppercase() }", Some(string("A"))),
        ("fun f() { val v = Char(65) }", Some(character('A'))),
        ("fun f() { val v = Int.MAX_VALUE }", Some(C::Int(i32::MAX))),
        // A comparison that runs follows IEEE 754.
        (
            "fun f() { val v = Double.NaN == Double.NaN }",
            Some(C::Boolean(false)),
        ),
        (
            "fun f() { val v = Double.NaN < 1.0 }",
            Some(C::Boolean(false)),
        ),
        ("fun f() { val v = -0.0 == 0.0 }", Some(C::Boolean(true))),
        ("fun f() { val v = f() }", None),
    ] {
        assert_eq!(in_function(text), expected, "{text}");
    }
}

/// A parameter or a local hides a constant of its name from its declaration
/// on.
#[test]
fn a_local_variable_hides_a_constant() {
    for (text, expected) in [
        ("const val A = 1\nfun f(A: Int) { val v = A }", None),
        ("const val A = 1\nfun f() { val A = g()\nval v = A }", None),
        (
            "const val A = 1\nfun f() { { val A = g() }\nval v = A }",
            Some(C::Int(1)),
        ),
        (
            "const val A = 1\nfun f(B: Int) { val v = A }",
            Some(C::Int(1)),
        ),
    ] {
        assert_eq!(in_function(text), expected, "{text}");
    }
}

/// A local function goes before an intrinsic of its name, and an extension
/// whose receiver the function has takes a call without one.
#[test]
fn a_nearer_function_takes_the_call_of_an_intrinsic() {
    for (text, expected) in [
        (
            "fun f() { fun String.uppercase() = \"x\"\nval v = \"a\".uppercase() }",
            None,
        ),
        (
            "fun f() { fun String.lowercase() = \"x\"\nval v = \"a\".uppercase() }",
            Some(string("A")),
        ),
        ("fun f() { fun Char(x: Int) = 'x'\nval v = Char(65) }", None),
        (
            "fun f() { fun Char(x: Int) = 'x'\nval v = Char(code = 65) }",
            Some(character('A')),
        ),
        (
            "fun f() { fun Char(x: String = \"\", code: Int) = 'x'\nval v = Char(code = 65) }",
            None,
        ),
        (
            "fun Int.Char(x: Int) = 'x'\nfun Int.f() { val v = Char(65) }",
            None,
        ),
        (
            "fun String.Chars(x: Int) = 'x'\nfun Int.f() { val v = Char(65) }",
            Some(character('A')),
        ),
    ] {
        assert_eq!(in_function(text), expected, "{text}");
    }
}

#[test]
fn invoke_rival_requires_its_context_arguments() {
    let own = "class I\ncontext(c: Int) operator fun I.invoke() = \"x\"\nval String.uppercase: I get() = I()\n";
    for (context, expected) in [
        ("", Some(string("A"))),
        ("context(c: Int) ", None),
        ("context(c: Boolean) ", Some(string("A"))),
    ] {
        let source = format!("{own}{context}fun f() {{ val v = \"a\".uppercase() }}");
        assert_eq!(in_function(&source), expected, "{context}");
    }
}

fn named(name: &str) -> TypeRef {
    TypeRef::named(Vec::new(), vlie_item_tree::Name::new(name))
}

fn nullable(name: &str) -> TypeRef {
    match named(name) {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            ..
        } => TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable: vlie_type_model::Nullability::Nullable,
        },
        other => other,
    }
}

/// A literal takes its type from the parameter, a nullable one included, and
/// a parameter of no built-in type keeps the value as it is.
#[test]
fn a_default_has_the_type_of_its_parameter() {
    let long = || Some(C::Long(1));
    let byte = || Some(C::Byte(1));
    for (expected_type, written, expected) in [
        (named("Long"), "1", long()),
        (nullable("Long"), "1", long()),
        (
            TypeRef::DefinitelyNonNull(Box::new(nullable("Long"))),
            "1",
            long(),
        ),
        (named("Byte"), "1", byte()),
        (nullable("Byte"), "1", byte()),
        (named("Byte"), "1 + 1", None),
        (named("Byte"), "128", None),
        (named("Int"), "1L", None),
        (named("UByte"), "1u", Some(C::Unsigned(U::Byte(1)))),
        (nullable("UByte"), "1u", Some(C::Unsigned(U::Byte(1)))),
        (named("UByte"), "256u", None),
        (named("UByte"), "1", None),
        (named("String"), "\"a\"", Some(string("a"))),
        (named("String"), "1", None),
        (named("Any"), "1", Some(C::Int(1))),
        (nullable("Any"), "\"a\"", Some(string("a"))),
        (named("Missing"), "1", Some(C::Int(1))),
        (nullable("Any"), "null", None),
        (named("Int"), "g()", None),
    ] {
        let text = format!("val v = {written}\n");
        let (db, file) = kotlin_db(&[&text], &[], KotlinVersion::V2_5, &[]);
        let (func, body) = property(db.db(), file, "v");
        assert_eq!(
            kotlin_default_value(db.db(), func, &body, &expected_type),
            expected,
            "{expected_type:?} = {written}"
        );
    }
}

#[test]
fn named_varargs_take_arrays_and_positional_varargs_take_elements() {
    let base = "fun Char(vararg code: Int) = 'x'\n";
    for (argument, expected) in [("65", None), ("code = 65", Some(character('A')))] {
        let text = format!("{base}fun f() {{ val v = Char({argument}) }}");
        assert_eq!(in_function(&text), expected, "{argument}");
    }
}

#[test]
fn local_operator_invoke_rivals_take_the_call() {
    let base = "class I\nval String.uppercase: I get() = I()\n";
    for (modifier, expected) in [("operator ", None), ("", Some(string("A")))] {
        let text = format!(
            "{base}fun f() {{ {modifier}fun I.invoke() = \"x\"; val v = \"a\".uppercase() }}"
        );
        assert_eq!(in_function(&text), expected, "{modifier}");
        let text = format!(
            "{base}fun f() {{ {modifier}fun I.invoke() = \"x\"; class Local {{ fun m() {{ val v = \"a\".uppercase() }} }} }}"
        );
        let (db, file) = kotlin_db(&[&text], &[], KotlinVersion::V2_5, &[]);
        let db = db.db();
        let index = item_tree(db, file)
            .items
            .iter()
            .rposition(|item| matches!(item, Item::Function(_)))
            .unwrap();
        let creator =
            FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(index as u32), 0);
        let func = vlie_hir_queries::inner_class_bodies(
            db,
            creator,
            vlie_hir_queries::InnerClass::Local(0),
        )[0];
        let value = initializer(&function_body(db, func).body, "v");
        assert_eq!(
            kotlin_constant_value(db, func, value),
            expected,
            "captured {modifier}"
        );
    }
}

#[test]
fn context_arguments_keep_nullability_and_generic_types() {
    let own = "class I\nclass List<out T>\nval String.uppercase: I get() = I()\n";
    for (required, supplied, expected) in [
        ("Int", "Int?", Some(string("A"))),
        ("Int", "Int", None),
        ("Int?", "Int", None),
        ("List<String>", "List<Int>", Some(string("A"))),
        ("List<String>", "List<String>", None),
        ("List<Any>", "List<String>", None),
    ] {
        let text = format!(
            "{own}context(c: {required}) operator fun I.invoke() = \"x\"\ncontext(c: {supplied}) fun f() {{ val v = \"a\".uppercase() }}"
        );
        assert_eq!(in_function(&text), expected, "{required} from {supplied}");
    }
    for (required, supplied, expected) in [
        ("T", "Int", None),
        ("T", "String", Some(string("A"))),
        ("T", "Int?", Some(string("A"))),
        ("T?", "Int?", None),
    ] {
        let text = format!(
            "{own}class T\ncontext(c: {required}) operator fun <T : Number> I.invoke() = \"x\"\ncontext(c: {supplied}) fun f() {{ val v = \"a\".uppercase() }}"
        );
        assert_eq!(in_function(&text), expected, "{required} from {supplied}");
    }
    for (receiver, expected) in [("List<Int>", Some(string("A"))), ("List<String>", None)] {
        let text = format!(
            "{own}context(c: List<String>) operator fun I.invoke() = \"x\"\nfun {receiver}.f() {{ val v = \"a\".uppercase() }}"
        );
        assert_eq!(in_function(&text), expected, "{receiver}");
    }
}
