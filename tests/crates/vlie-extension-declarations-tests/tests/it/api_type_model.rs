// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The extension model of the types and annotation values a source writes.

use vlie_extension_abi::{self as api, AnnotationValue};
use vlie_salsa::TestDb;

use crate::support::*;

/// The type of the field `f`, which a Java class declares as `written`.
fn java_type(written: &str) -> String {
    let (db, file) = TestDb::single_java(&format!("class C<T> {{ {written} f; }}"));
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    api_text(&class.fields[0].ty)
}

/// The type of the property `p`, which a Kotlin class declares as `written`.
/// A `!` marks one that says it is not null, which each does without a `?`.
fn kotlin_type(written: &str) -> String {
    let (db, file) = TestDb::single_kotlin(&format!("class C<T> {{ val p: {written} }}"));
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    optional(class.properties[0].ty.as_ref())
}

fn optional(ty: Option<&api::Type>) -> String {
    ty.map_or("-".into(), api_text)
}

#[test]
fn a_java_type_is_the_type_as_it_is_written() {
    for written in [
        "String",
        "java.util.List<String>",
        "Map<String, List<T>>",
        "java.util.Map.Entry",
        "T",
        "List<?>",
        "List<? extends T>",
        "List<? super java.lang.Integer>",
        "int",
        "boolean",
        "byte",
        "short",
        "long",
        "float",
        "double",
        "char",
        "int[]",
        "String[][]",
        "List<int[]>",
    ] {
        assert_eq!(java_type(written), written);
    }
    // An annotation is no part of the type it is on.
    assert_eq!(java_type("@A String"), "String");
    assert_eq!(java_type("List<@A String>"), "List<String>");
    assert_eq!(java_type("java.lang.@A String"), "java.lang.String");
}

#[test]
fn a_kotlin_type_keeps_its_nullability_and_function_shape() {
    for (written, expected) in [
        ("String", "String!"),
        ("String?", "String?"),
        (
            "kotlin.collections.List<String?>",
            "kotlin.collections.List<String?>!",
        ),
        ("List<out T>", "List<? extends T!>!"),
        ("List<in T?>", "List<? super T?>!"),
        ("List<*>", "List<?>!"),
        ("T & Any", "T!"),
        ("() -> Unit", "(()->Unit!)!"),
        ("(Int, String?) -> T", "((Int!, String?)->T!)!"),
        ("(a: Int) -> Unit", "((Int!)->Unit!)!"),
        ("String.(Int) -> Unit", "(String!.(Int!)->Unit!)!"),
        ("suspend () -> Unit", "(suspend ()->Unit!)!"),
        ("(() -> Unit)?", "(()->Unit!)?"),
        ("((Int) -> Int) -> Int", "((((Int!)->Int!)!)->Int!)!"),
        ("(String)", "String!"),
        ("Array<Int>", "Array<Int!>!"),
    ] {
        assert_eq!(kotlin_type(written), expected, "{written}");
    }
}

/// A parameter of variable arity is an array inside its function: Java's
/// `String...` is `String[]` (JLS 8.4.1), and Kotlin's is the array of its
/// element's primitive type where there is one.
#[test]
fn a_parameter_of_variable_arity_is_an_array() {
    let (db, file) = TestDb::single_java(
        "class C { void m(int... a) {} void m(String[]... b) {} C(Object... c) {} }",
    );
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert_eq!(
        class_lines(&class)[1..],
        [
            "#2 constructor package (Object[] c)",
            "#0 method package open m(int[] a): void",
            "#1 method package open m(String[][] b): void",
        ]
    );
    for (element, expected) in [
        ("Int", "kotlin.IntArray!"),
        ("Boolean", "kotlin.BooleanArray!"),
        ("kotlin.Char", "kotlin.CharArray!"),
        ("UInt", "kotlin.UIntArray!"),
        ("Int?", "kotlin.Array<? extends Int?>!"),
        ("String", "kotlin.Array<? extends String!>!"),
        ("Array<Int>", "kotlin.Array<? extends Array<Int!>!>!"),
    ] {
        let (db, file) = TestDb::single_kotlin(&format!(
            "class C(vararg val a: {element}) {{ fun m(vararg b: {element}, c: {element}) {{}} }}"
        ));
        let class = source_class(&db, file.file_id(db.db()), "", "C");
        let of_property = class.properties[0].ty.as_ref().map(api_text);
        assert_eq!(of_property.as_deref(), Some(expected), "{element}");
        assert_eq!(
            api_text(&class.constructors[0].params[0].ty),
            expected,
            "{element}"
        );
        let params = &class.methods[0].params;
        assert_eq!(api_text(&params[0].ty), expected, "{element}");
        assert_ne!(
            api_text(&params[1].ty),
            expected,
            "{element}: the parameter after it"
        );
    }
}

/// The model has no place for the context of a function type, and a type
/// without it would be another type, so the whole type is unknown.
#[test]
fn a_type_the_model_cannot_say_is_unknown() {
    assert_eq!(kotlin_type("context(String) () -> Unit"), "other");
    assert_eq!(
        kotlin_type("List<context(String) () -> Unit>"),
        "List<other>!"
    );
    let (db, file) = TestDb::single_kotlin("class C { val p: }");
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert!(
        ["-", "other"].contains(&optional(class.properties[0].ty.as_ref()).as_str()),
        "{:?}",
        class.properties[0].ty
    );
}

#[test]
fn a_type_parameter_keeps_every_bound() {
    let (db, file) = TestDb::single_java(
        "class C { <A, B extends Number & Comparable<B>, D extends A> void m() {} }",
    );
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert_eq!(
        class_lines(&class)[1],
        "#0 method package open <A, B: Number & Comparable<B>, D: A>m(): void"
    );
    let (db, file) = TestDb::single_kotlin(
        "class C { fun <A, B : Number> m() where B : Comparable<B>, A : Any? {} }",
    );
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert_eq!(
        class_lines(&class)[1],
        "#0 method public final <A: Any?, B: Number! & Comparable<B!>!>m(): -"
    );
}

/// The values of the annotation `written` on a class.
fn java_values(written: &str) -> Vec<(String, AnnotationValue)> {
    let (db, file) = TestDb::single_java(&format!("import a.In; {written} class C {{}}"));
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    let [annotation] = &class.annotations[..] else {
        panic!("one annotation: {:?}", class.annotations);
    };
    annotation
        .values
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

#[test]
fn an_annotation_element_has_the_value_it_is_written_with() {
    for (written, expected) in [
        ("true", "true"),
        ("false", "false"),
        ("\"text\"", "\"text\""),
        ("\"a\\tb\"", "\"a\\tb\""),
        ("String.class", "String.class"),
        ("java.util.List.class", "java.util.List.class"),
        ("Level.LOW", "LOW"),
        ("a.b.Level.LOW", "LOW"),
        ("LOW", "LOW"),
        ("@In(\"x\")", "@In:a.In(value = \"x\")"),
        ("@Out", "@Out:?"),
        ("{}", "{}"),
        ("{true, \"a\", LOW}", "{true, \"a\", LOW}"),
        ("{@In, @In}", "{@In:a.In, @In:a.In}"),
        // The model says nothing of a number or of a constant expression.
        ("1", "other"),
        ("1 + 2", "other"),
    ] {
        let values = java_values(&format!("@A({written})"));
        let [(name, value)] = &values[..] else {
            panic!("one value for {written}: {values:?}");
        };
        assert_eq!(
            (name.as_str(), value_text(value).as_str()),
            ("value", expected),
            "{written}"
        );
    }
}

#[test]
fn an_element_has_its_name_and_value_alone_is_named_value() {
    let texts = |written| -> Vec<String> {
        java_values(written)
            .iter()
            .map(|(name, value)| format!("{name} = {}", value_text(value)))
            .collect()
    };
    assert_eq!(texts("@A"), [""; 0]);
    assert_eq!(texts("@A()"), [""; 0]);
    assert_eq!(texts("@A(true)"), ["value = true"]);
    assert_eq!(
        texts("@A(b = true, a = \"x\", value = LOW)"),
        ["b = true", "a = \"x\"", "value = LOW"]
    );
}

/// An annotation shows wherever the model has a place for one.
#[test]
fn each_declaration_carries_its_own_annotations() {
    let (db, file) = TestDb::single_java(
        "@A class C { @B int f; @D C(@E int p) {} @F void m(@G int q, int r) {} }",
    );
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert_eq!(
        class_lines(&class),
        [
            "@A:? package open class /C",
            "#0 field @B:? package int f",
            "#1 constructor @D:? package (@E:? int p)",
            "#2 method @F:? package open m(@G:? int q, int r): void",
        ]
    );
    let (db, file) = TestDb::single_kotlin("@A class C { @B val p = 1\n @D fun m(@E x: Int) {} }");
    let class = source_class(&db, file.file_id(db.db()), "", "C");
    assert_eq!(
        class_lines(&class),
        [
            "@A:? public final class /C",
            "#0 val @B:? public final p: - =",
            "#1 method @D:? public final m(@E:? Int! x): -",
        ]
    );
}
