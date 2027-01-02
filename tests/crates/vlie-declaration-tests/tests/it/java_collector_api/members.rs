// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Methods, fields, constructors, initializers, enum constants and parameters.

use vlie_item_tree::MemberItem;

use super::{check_members, class, lines};

#[test]
fn a_method_keeps_each_part_of_its_signature() {
    check_members(&[
        (
            "abstract class C { public abstract <T extends A & B, U> java.util.List<T> m(U u, int i) throws X, p.Y; }",
            &["public abstract <T extends A & B, U> java.util.List<T> m(U u, int i) throws X, p.Y"],
        ),
        (
            "class C { static void m() {} private native int n(); }",
            &["static void m() {}", "private native int n()"],
        ),
        (
            "class C { @A @p.B(1) protected final synchronized strictfp int m() { return 1; } }",
            &["@A @p.B protected final synchronized strictfp int m() {}"],
        ),
        // JLS 8.4: dimensions after the parameters belong to the result.
        (
            "class C { int m()[] { return null; } String[] n(int a)[][] { return null; } }",
            &["[int] m() {}", "[[[String]]] n(int a) {}"],
        ),
    ]);
}

#[test]
fn an_interface_method_is_abstract_and_public_unless_it_says_otherwise() {
    // JLS 9.4. A body is an error on an abstract method and makes it no other.
    for owner in ["interface I", "@interface I"] {
        for (written, expected) in [
            ("void m();", "public abstract void m()"),
            ("public void m();", "public abstract void m()"),
            ("abstract void m();", "public abstract void m()"),
            ("void m() {}", "public abstract void m() {}"),
            ("default void m() {}", "public default void m() {}"),
            ("default void m();", "public default void m()"),
            ("static void m() {}", "public static void m() {}"),
            ("static void m();", "public static void m()"),
            ("private void m() {}", "private void m() {}"),
            ("private void m();", "private void m()"),
            ("private static void m() {}", "private static void m() {}"),
            ("protected void m();", "protected abstract void m()"),
        ] {
            let text = format!("{owner} {{ {written} }}");
            assert_eq!(lines(&class(&text).members), [expected], "{text}");
        }
    }
}

#[test]
fn a_class_method_gets_no_implicit_modifier() {
    for owner in ["class C", "record C()", "enum C"] {
        let text = format!("{owner} {{ ; void m(); }}");
        assert_eq!(
            lines(&class(&text).members)
                .iter()
                .filter(|line| line.contains("m()"))
                .collect::<Vec<_>>(),
            ["void m()"],
            "{text}"
        );
    }
}

#[test]
fn an_annotation_element_tells_whether_it_has_a_default() {
    check_members(&[
        (
            "@interface A { int a(); int b() default 1; String[] c() default {}; int[] d() default {1, 2}; B e() default @B; Class<?> f() default A.class; int g() default ; }",
            &[
                "public abstract int a()",
                "public abstract int b() = value",
                "public abstract [String] c() = value",
                "public abstract [int] d() = value",
                "public abstract B e() = value",
                "public abstract Class<?> f() = value",
                "public abstract int g() = value",
            ],
        ),
        // `default` among the modifiers gives no value.
        (
            "interface I { default int m() { return 1; } }",
            &["public default int m() {}"],
        ),
    ]);
}

#[test]
fn an_interface_field_is_a_public_constant() {
    for (owner, written, expected) in [
        ("interface I", "int A = 1;", "public static final int A ="),
        ("@interface I", "int A = 1;", "public static final int A ="),
        (
            "interface I",
            "public int A = 1;",
            "public static final int A =",
        ),
        // Not allowed, and still what it says.
        (
            "interface I",
            "private int A = 1;",
            "private static final int A =",
        ),
        ("class C", "int A = 1;", "int A ="),
        (
            "class C",
            "protected static transient volatile int A;",
            "protected static transient volatile int A",
        ),
    ] {
        let text = format!("{owner} {{ {written} }}");
        assert_eq!(lines(&class(&text).members), [expected], "{text}");
    }
}

#[test]
fn each_variable_of_a_field_declaration_is_a_field() {
    check_members(&[
        (
            "class C { @A private final int a, b = 2, c[] = {1}, d[][]; }",
            &[
                "@A private final int a",
                "@A private final int b =",
                "@A private final [int] c =",
                "@A private final [[int]] d",
            ],
        ),
        // JLS 10.2: brackets on the type stand on every variable, inside
        // the ones after a name.
        (
            "class C { int @A [] a, b @B []; }",
            &["@A [int] a", "@B [@A [int]] b"],
        ),
        (
            "class C { int a, , b; int c, ; }",
            &["int a", "int b", "int c"],
        ),
        // A name that is a keyword names no variable.
        ("class C { int assert; int b; }", &["int b"]),
        ("class C { x = 5; }", &[]),
    ]);
}

#[test]
fn the_variables_of_one_declaration_have_ids_in_order() {
    let members = class("class C { int a, b; void m() {} }").members;
    let ids: Vec<u32> = members
        .iter()
        .map(|m| match m {
            MemberItem::Field(f) => f.ast_id.0,
            MemberItem::Method(m) => m.ast_id.0,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[test]
fn a_constructor_keeps_each_part_of_its_signature() {
    check_members(&[
        (
            "class C { C() {} @A private <T extends X> C(T t, int... i) throws E, p.F {} }",
            &[
                "new()",
                "@A private <T extends X> new(T t, vararg [int] i) throws E, p.F",
            ],
        ),
        // A constructor of another name is a method with no result type,
        // which javac reads as a constructor.
        (
            "class C { protected C(int i[]) {} }",
            &["protected new([int] i)"],
        ),
    ]);
}

#[test]
fn an_initializer_tells_static_from_instance() {
    check_members(&[(
        "class C { { } static { } int a; { int b; } }",
        &["{}", "static {}", "int a", "{}"],
    )]);
}

#[test]
fn an_enum_constant_keeps_its_annotations_and_body() {
    let implicit = |line: &str| {
        line.starts_with("public static [E] values") || line.starts_with("public static E valueOf")
    };
    for (constants, expected) in [
        ("A", &["A"][..]),
        ("A(1), B(2, 3)", &["A", "B"]),
        ("A, B,", &["A", "B"]),
        ("@X @p.Y A, B", &["@X @p.Y A", "B"]),
        (
            "/** @deprecated no */ A, /** doc */ B",
            &["deprecated A", "B"],
        ),
        ("A {}, B(1) {}", &["A {  }", "B {  }"]),
        (
            "A { int f; void m() {} class N {} { } }",
            &["A { int f; void m() {}; class N; {} }"],
        ),
        (
            "A { record N() {} interface I {} }",
            &["A { static record N(); static interface I }"],
        ),
        ("A; int f; E() {}", &["A", "int f", "new()"]),
    ] {
        let text = format!("enum E {{ {constants} }}");
        let found: Vec<String> = lines(&class(&text).members)
            .into_iter()
            .filter(|line| !implicit(line))
            .collect();
        assert_eq!(found, expected, "{text}");
    }
}

/// The parameters of `void m(written) {}` as one text.
fn parameters(written: &str) -> String {
    let text = format!("class C {{ void m({written}) {{}} }}");
    match &class(&text).members[..] {
        [MemberItem::Method(m)] => super::params(&m.params),
        members => panic!("one method in {text:?}: {members:?}"),
    }
}

#[test]
fn a_parameter_keeps_its_modifiers_type_and_name() {
    for (written, expected) in [
        ("", "()"),
        ("int a", "(int a)"),
        ("final int a, @A String b", "(final int a, @A String b)"),
        ("@A final @B int a", "(@A @B final int a)"),
        ("int a[]", "([int] a)"),
        ("int a[][]", "([[int]] a)"),
        ("String[] a[]", "([[String]] a)"),
        ("int... a", "(vararg [int] a)"),
        ("int[]... a", "(vararg [[int]] a)"),
        ("final int... a", "(final vararg [int] a)"),
        (
            "java.util.@A List<@B String> a",
            "(@A java.util.List<@B String> a)",
        ),
    ] {
        assert_eq!(parameters(written), expected, "{written}");
    }
}

#[test]
fn annotated_dimensions_keep_their_order() {
    // JLS 9.7.4 and 10.2: the first bracket pair is the outermost array, the
    // pairs after a name come before the ones on the type, and `...` is the
    // innermost of those written with the type.
    for (written, expected) in [
        ("String @A [] @B [] a", "(@A [@B [String]] a)"),
        ("String @A [] a @B []", "(@B [@A [String]] a)"),
        ("String @A [] @B ... a", "(vararg @A [@B [String]] a)"),
        ("String @A ... a", "(vararg @A [String] a)"),
        ("@X String @A ... a", "(@X vararg @A [String] a)"),
    ] {
        assert_eq!(parameters(written), expected, "{written}");
    }
}

#[test]
fn a_receiver_parameter_takes_no_argument() {
    for (written, expected) in [
        ("C this", "()"),
        ("@A C this, int a", "(int a)"),
        ("p.C<T> this, int a", "(int a)"),
        ("Outer Outer.this", "()"),
        // Not a receiver.
        ("C that", "(C that)"),
    ] {
        assert_eq!(parameters(written), expected, "{written}");
    }
    check_members(&[(
        "class C { class D { D(C C.this, int a) {} } }",
        &["class D"],
    )]);
}

#[test]
fn a_malformed_parameter_keeps_its_place() {
    for (written, expected) in [
        ("int", "(int)"),
        ("String, int b", "(String, int b)"),
        ("int enum, int b", "(int, int b)"),
        ("List<> a", "(List a)"),
    ] {
        assert_eq!(parameters(written), expected, "{written}");
    }
}
