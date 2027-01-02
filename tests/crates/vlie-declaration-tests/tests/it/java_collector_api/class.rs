// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class, interface, enum, record and annotation interface declarations: the
//! header each writes and the members the language adds to it.

use vlie_item_tree::{ClassItem, FileAstId, MemberItem, Name, TypeRef, synthesize_enum_members};
use vlie_type_model::Nullability;

use super::{check_headers, check_members, class, lines};

#[test]
fn a_header_keeps_each_clause_of_its_kind() {
    check_headers(&[
        ("class C {}", "class C"),
        (
            "public abstract class C<T, U extends Number> extends p.Base<T> implements A, q.B<U> {}",
            "public abstract class C<T, U extends Number> extends p.Base<T> implements A, q.B<U>",
        ),
        // An interface writes its superinterfaces after `extends`.
        (
            "interface I<T> extends A, B<T> {}",
            "interface I<T> implements A, B<T>",
        ),
        ("enum E implements A, B {}", "enum E implements A, B"),
        (
            "record R<T>(T a, int b) implements A {}",
            "record R<T>(T a, int b) implements A",
        ),
        ("@interface A {}", "@interface A"),
        (
            "sealed class S extends B implements I permits X, p.Y {}",
            "sealed class S extends B implements I permits X, p.Y",
        ),
        (
            "sealed interface S extends I permits X {}",
            "sealed interface S implements I permits X",
        ),
        ("@A @p.B final class C {}", "@A @p.B final class C"),
    ]);
}

#[test]
fn a_clause_the_kind_cannot_write_adds_no_supertype() {
    check_headers(&[
        // Only a class has a superclass, and only one (JLS 8.1.4).
        ("record R() extends B {}", "record R()"),
        ("enum E extends B {}", "enum E"),
    ]);
    let both = class("class C extends A, B implements I {}");
    assert_eq!(
        both.superclass.as_ref().map(super::ty).as_deref(),
        Some("A")
    );
}

#[test]
fn a_missing_name_leaves_the_class_unnamed() {
    // `permits` is a contextual keyword, an identifier token of its own, and
    // names nothing.
    check_headers(&[
        ("class {}", "class _"),
        ("class extends B {}", "class _ extends B"),
        (
            "class extends B permits C {}",
            "class _ extends B permits C",
        ),
        (
            "sealed interface extends I permits A {}",
            "sealed interface _ implements I permits A",
        ),
        ("enum {}", "enum _"),
        ("@interface {}", "@interface _"),
    ]);
}

#[test]
fn a_contextual_keyword_can_name_a_declaration() {
    check_headers(&[
        ("class permits {}", "class permits"),
        ("class module permits open {}", "class module permits open"),
        ("record with(int to) {}", "record with(int to)"),
    ]);
}

#[test]
fn an_enum_that_names_itself_declares_values_and_value_of() {
    check_members(&[
        (
            "enum E { A, B }",
            &[
                "A",
                "B",
                "public static [E] values()",
                "public static E valueOf(String name)",
            ],
        ),
        (
            "enum E {}",
            &[
                "public static [E] values()",
                "public static E valueOf(String name)",
            ],
        ),
        // No type stands for an enum without a name.
        ("enum { A }", &["A"]),
    ]);
}

#[test]
fn a_written_values_or_value_of_replaces_only_its_own_signature() {
    let values = "public static [E] values()";
    let value_of = "public static E valueOf(String name)";
    for (written, line, added) in [
        (
            "static void values() {}",
            "static void values() {}",
            &[value_of][..],
        ),
        (
            "static void values(int i) {}",
            "static void values(int i) {}",
            &[values, value_of],
        ),
        ("int values;", "int values", &[values, value_of]),
        (
            "static E valueOf(String s) { return A; }",
            "static E valueOf(String s) {}",
            &[values],
        ),
        (
            "static E valueOf(java.lang.String s) { return A; }",
            "static E valueOf(java.lang.String s) {}",
            &[values],
        ),
        // An annotation on the type changes no signature.
        (
            "static E valueOf(java.lang.@T String s) { return A; }",
            "static E valueOf(@T java.lang.String s) {}",
            &[values],
        ),
        (
            "static E valueOf(p.String s) { return A; }",
            "static E valueOf(p.String s) {}",
            &[values, value_of],
        ),
        (
            "static E valueOf(lang.String s) { return A; }",
            "static E valueOf(lang.String s) {}",
            &[values, value_of],
        ),
        (
            "static E valueOf(String<E> s) { return A; }",
            "static E valueOf(String<E> s) {}",
            &[values, value_of],
        ),
        (
            "static E valueOf(double d) { return A; }",
            "static E valueOf(double d) {}",
            &[values, value_of],
        ),
        (
            "static E valueOf(String[] s) { return A; }",
            "static E valueOf([String] s) {}",
            &[values, value_of],
        ),
        (
            "static E valueOf(String s, int i) { return A; }",
            "static E valueOf(String s, int i) {}",
            &[values, value_of],
        ),
    ] {
        let text = format!("enum E {{ A; {written} }}");
        let expected: Vec<&str> = ["A", line]
            .into_iter()
            .chain(added.iter().copied())
            .collect();
        assert_eq!(lines(&class(&text).members), expected, "{text}");
    }
}

#[test]
fn a_method_of_a_constant_body_does_not_replace_the_enums() {
    check_members(&[(
        "enum E { A { void values() {} } }",
        &[
            "A { void values() {} }",
            "public static [E] values()",
            "public static E valueOf(String name)",
        ],
    )]);
}

#[test]
fn the_enums_own_type_is_not_null_in_its_implicit_methods() {
    let not_null = |t: &TypeRef| {
        matches!(
            t,
            TypeRef::Named {
                nullable: Nullability::NotNull,
                ..
            }
        )
    };
    let members = class("enum E { A }").members;
    let [_, MemberItem::Method(values), MemberItem::Method(value_of)] = &members[..] else {
        panic!("a constant and two methods: {members:?}");
    };
    let Some(TypeRef::Array { element, .. }) = &values.return_type else {
        panic!("an array: {values:?}");
    };
    assert!(not_null(element), "{element:?}");
    assert!(value_of.return_type.as_ref().is_some_and(not_null));
    assert!(not_null(&value_of.params[0].type_ref), "{value_of:?}");
}

#[test]
fn implicit_enum_members_are_added_to_any_member_list() {
    let id = FileAstId(7);
    let mut members = Vec::new();
    synthesize_enum_members(id, None, &mut members);
    assert!(members.is_empty(), "no name gives no type: {members:?}");
    synthesize_enum_members(id, Some(&Name::new("E")), &mut members);
    let added = lines(&members);
    assert_eq!(added.len(), 2, "{added:?}");
    assert!(
        members
            .iter()
            .all(|m| matches!(m, MemberItem::Method(f) if f.ast_id == id)),
        "{members:?}"
    );
    synthesize_enum_members(id, Some(&Name::new("E")), &mut members);
    assert_eq!(lines(&members), added, "a second call finds both");
}

#[test]
fn a_record_declares_a_constructor_fields_and_accessors() {
    check_members(&[
        ("record R() {}", &["new()"]),
        (
            "public record R(int a, java.util.List<String> b) {}",
            &[
                "public new(int a, java.util.List<String> b)",
                "private final int a",
                "private final java.util.List<String> b",
                "public int a()",
                "public java.util.List<String> b()",
            ],
        ),
        (
            "protected record R(int a) {}",
            &[
                "protected new(int a)",
                "private final int a",
                "public int a()",
            ],
        ),
        (
            "private record R(int a) {}",
            &[
                "private new(int a)",
                "private final int a",
                "public int a()",
            ],
        ),
        // JLS 8.10.1: a varargs component's field and accessor are an array.
        (
            "record R(String... a) {}",
            &[
                "new(vararg [String] a)",
                "private final [String] a",
                "public [String] a()",
            ],
        ),
        // javac reports the brackets and still reads them into the type.
        (
            "record R(int a[], @X long[] b[]) {}",
            &[
                "new([int] a, @X [[long]] b)",
                "private final [int] a",
                "private final [[long]] b",
                "public [int] a()",
                "public [[long]] b()",
            ],
        ),
    ]);
}

#[test]
fn a_record_component_keeps_its_annotations() {
    check_headers(&[
        (
            "record R(@A int a, @B @p.C String... b) {}",
            "record R(@A int a, @B @p.C vararg [String] b)",
        ),
        // `final` isn't allowed there and adds nothing.
        ("record R(final int a) {}", "record R(int a)"),
    ]);
}

/// The constructors of the record `R(header) { body }`.
fn constructors(header: &str, body: &str) -> Vec<String> {
    let text = format!("record R({header}) {{ {body} }}");
    let members: Vec<MemberItem> = class(&text)
        .members
        .iter()
        .filter(|m| matches!(m, MemberItem::Constructor(_)))
        .cloned()
        .collect();
    lines(&members)
}

#[test]
fn a_written_canonical_constructor_is_the_only_one() {
    for (header, written) in [
        ("int a", "R(int b) { a = b; }"),
        ("int a", "R { }"),
        ("", "R() { }"),
        ("", "R { }"),
        ("String a", "R(java.lang.String b) { }"),
        ("java.lang.String a", "R(String b) { }"),
        ("java.util.Map.Entry a", "R(Map.Entry b) { }"),
        ("@A String a", "R(String b) { }"),
        ("java.lang.@A String a", "R(java.lang.String b) { }"),
        ("int[] a", "R(int b[]) { }"),
        ("int a[]", "R(int[] b) { }"),
        ("int... a", "R(int... b) { }"),
        ("int... a", "R { }"),
        (
            "java.util.List<String> a",
            "R(List<java.lang.String> b) { }",
        ),
        ("List<?> a", "R(List<?> b) { }"),
        ("List<? extends A> a", "R(List<? extends p.A> b) { }"),
        ("List<? super A> a", "R(List<? super A> b) { }"),
        ("int a, String b", "R(int x, String y) { }"),
    ] {
        let found = constructors(header, written);
        assert_eq!(found.len(), 1, "({header}) {written}: {found:?}");
    }
}

#[test]
fn a_constructor_of_another_signature_leaves_the_canonical_one_implicit() {
    for (header, written) in [
        ("int a", "R() { this(1); }"),
        ("int a", "R(long b) { this(1); }"),
        ("int a", "R(int b, int c) { this(1); }"),
        ("int a", "R(int[] b) { this(1); }"),
        ("int a", "R(Integer b) { this(1); }"),
        ("a.Foo a", "R(b.Foo b) { this(null); }"),
        ("a.b.Foo a", "R(a.Foo b) { this(null); }"),
        ("Foo a", "R(Bar b) { this(null); }"),
        ("int a, String b", "R(String b, int a) { this(a, b); }"),
        ("int[] a", "R(int[][] b) { this(null); }"),
        ("int... a", "R(long... b) { this(1); }"),
    ] {
        let found = constructors(header, written);
        assert_eq!(found.len(), 2, "({header}) {written}: {found:?}");
        assert_eq!(
            found[1],
            format!(
                "new{}",
                super::params(&class(&format!("record R({header}) {{}}")).record_components)
            ),
            "({header}) {written}"
        );
    }
}

#[test]
fn a_compact_constructor_takes_the_records_components() {
    check_members(&[(
        "record R(@A int a, String... b) { @B public R { } }",
        &[
            "@B public new(@A int a, vararg [String] b)",
            "private final int a",
            "private final [String] b",
            "public int a()",
            "public [String] b()",
        ],
    )]);
}

#[test]
fn a_written_accessor_or_field_replaces_the_implicit_one() {
    check_members(&[
        (
            "record R(int a, int b) { public int a() { return 1; } int b(int i) { return i; } }",
            &[
                "public int a() {}",
                "int b(int i) {}",
                "new(int a, int b)",
                "private final int a",
                "private final int b",
                "public int b()",
            ],
        ),
        // A record can't declare an instance field; a static one of the
        // component's name is the one field of that name.
        (
            "record R(int a) { static int a = 1; }",
            &["static int a =", "new(int a)", "public int a()"],
        ),
    ]);
}

#[test]
fn a_repeated_component_declares_one_field_and_accessor() {
    check_members(&[(
        "record R(int a, String a) {}",
        &[
            "new(int a, String a)",
            "private final int a",
            "public int a()",
        ],
    )]);
}

#[test]
fn a_record_keeps_the_place_of_a_component_it_cannot_read() {
    check_headers(&[
        ("record R(int, String b) {}", "record R(int, String b)"),
        // A `,` always has a component after it.
        ("record R(int a, ) {}", "record R(int a, !)"),
    ]);
    assert!(class("record R {}").record_components.is_empty());
}

fn nested(owner: &str, written: &str) -> ClassItem {
    let text = format!("{owner} {{ {written} }}");
    let members = class(&text).members;
    let found = members.iter().find_map(|m| match m {
        MemberItem::Nested(nested) => Some((**nested).clone()),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("a member type in {text:?}: {members:?}"))
}

#[test]
fn a_member_type_gets_the_modifiers_its_owner_implies() {
    // JLS 8.5.1, 8.9, 8.10.1, 9.5.
    for (written, in_class, in_interface) in [
        ("class N {}", "class N", "public static class N"),
        (
            "interface N {}",
            "static interface N",
            "public static interface N",
        ),
        ("enum N {}", "static enum N", "public static enum N"),
        (
            "record N() {}",
            "static record N()",
            "public static record N()",
        ),
        (
            "@interface N {}",
            "static @interface N",
            "public static @interface N",
        ),
        (
            "private final class N {}",
            "private final class N",
            "private static final class N",
        ),
        (
            "protected static class N {}",
            "protected static class N",
            "protected static class N",
        ),
    ] {
        for (owner, expected) in [
            ("class O", in_class),
            ("enum O", in_class),
            ("record O()", in_class),
            ("interface O", in_interface),
            ("@interface O", in_interface),
        ] {
            // An enum's constants end at the `;`; any other body allows one.
            let found = super::class_line(&nested(owner, &format!("; {written}")));
            assert_eq!(found, expected, "{written} in {owner}");
        }
    }
}

#[test]
fn an_implicit_canonical_constructor_has_the_access_of_its_record() {
    for (owner, written, expected) in [
        ("class O", "record N(int a) {}", "new(int a)"),
        ("interface O", "record N(int a) {}", "public new(int a)"),
        ("@interface O", "record N(int a) {}", "public new(int a)"),
        ("class O", "public record N(int a) {}", "public new(int a)"),
        // A written one keeps its own access, which here is a compile error
        // (JLS 8.10.4), and an overload is no canonical constructor.
        ("interface O", "record N(int a) { N { } }", "new(int a)"),
        (
            "interface O",
            "record N() { N(int a) { this(); } }",
            "new(int a)",
        ),
    ] {
        let members = nested(owner, written).members;
        assert_eq!(lines(&members)[0], expected, "{written} in {owner}");
    }
}

#[test]
fn synthesized_members_borrow_the_id_of_their_class() {
    for (text, written) in [
        ("class A {} record R(int a) { void m() {} }", 1),
        ("class A {} enum E { X }", 1),
    ] {
        let tree = super::tree(text);
        let c = super::top_classes(&tree)[1];
        let (own, added) = c.members.split_at(written);
        for m in own {
            let id = match m {
                MemberItem::Method(m) => m.ast_id,
                MemberItem::EnumConstant(c) => c.ast_id,
                other => panic!("{other:?}"),
            };
            assert!(id.0 > c.ast_id.0, "{text}: {m:?}");
        }
        assert!(!added.is_empty(), "{text}");
        for m in added {
            let id = match m {
                MemberItem::Method(m) => m.ast_id,
                MemberItem::Field(f) => f.ast_id,
                MemberItem::Constructor(c) => c.ast_id,
                other => panic!("{other:?}"),
            };
            assert_eq!(id, c.ast_id, "{text}: {m:?}");
        }
    }
}
