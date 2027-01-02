// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The scan that spares a class without a nullability annotation the name
//! resolution. It has to find one wherever the classification would.

use vlie_declaration_index::source_nullability::candidates::contains_candidate;
use vlie_item_tree::Item;
use vlie_salsa::TestDb;

/// Whether the first class of a text has a candidate.
fn scan(texts: &[String]) -> Vec<bool> {
    let mut fixture = TestDb::new();
    let files: Vec<_> = texts.iter().map(|text| fixture.add_java(text).0).collect();
    fixture.seal_workspace();
    files
        .into_iter()
        .map(|file| {
            let tree = vlie_item_tree::queries::item_tree(fixture.db(), file);
            let Item::Class(class) = &tree.items[0] else {
                panic!("no class")
            };
            contains_candidate(class)
        })
        .collect()
}

/// Positions that have a type, each alone in its class.
const TYPED: [&str; 31] = [
    "class C { @N A f; }",
    "class C { A<@N B> f; }",
    "class C { A<D<@N B>> f; }",
    "class C { A<? extends @N B> f; }",
    "class C { A<? super @N B> f; }",
    "class C { A @N [] f; }",
    "class C { A<@N B[]> f; }",
    "class C { A [] @N [] f; }",
    "class C { O.@N I f; }",
    "class C { O<@N A>.I f; }",
    "class C { @N A m() { return null; } }",
    "class C { A<@N B> m() { return null; } }",
    "class C { void m(@N A a) {} }",
    "class C { void m(A a, B<@N A> b) {} }",
    "class C { void m(A @N ... a) {} }",
    "class C { <T extends @N A> void m() {} }",
    "class C { void m() throws X, @N Y {} }",
    "class C { C(@N A a) {} }",
    "class C { C(B<@N A> a) {} }",
    "class C { <T extends @N A> C() {} }",
    "class C { C() throws @N X {} }",
    "class C extends A<@N B> {}",
    "class C implements A, B<@N D> {}",
    "sealed class C permits A, @N B {}",
    "class C<T, U extends @N A> {}",
    "class C<T extends A & @N B> {}",
    "record C(A a, @N B b) {}",
    "record C(A<@N B> a) {}",
    "class C { class I { class J { @N A f; } } }",
    "enum C { ONE, TWO { @N A f; } }",
    "enum C { ONE { class I { A<@N B> f; } } }",
];

/// Positions whose annotation is about no type, or that only a body has.
const UNTYPED: [&str; 7] = [
    "@N class C { A f; }",
    "class C<@N T> {}",
    "class C { @N C() {} }",
    "enum C { @N ONE }",
    "class C { void m() { @N A a; } }",
    "class C { void m() { class L { @N A f; } } }",
    "class C { static { @N A a; } }",
];

/// Only the simple name counts here. Which class it is comes later, so a
/// name that turns out to be another class is a candidate.
#[test]
fn a_recognized_name_is_found_wherever_a_type_is_written() {
    let names = [
        ("@Nullable", true),
        ("@NonNull", true),
        ("@Nonnull", true),
        ("@NotNull", true),
        ("@CheckForNull", true),
        ("@any.other.Nullable", true),
        ("@Nullable(when = 1)", true),
        ("@Deprecated @Nullable", true),
        ("@nullable", false),
        ("@NullableX", false),
        ("@Null", false),
        ("@Nullable.Inner", false),
        ("", false),
    ];
    for (annotation, candidate) in names {
        for (positions, typed) in [(&TYPED[..], true), (&UNTYPED, false)] {
            let texts: Vec<String> = positions
                .iter()
                .map(|text| text.replace("@N", annotation))
                .collect();
            for (text, found) in texts.iter().zip(scan(&texts)) {
                assert_eq!(found, candidate && typed, "{text}");
            }
        }
    }
}

/// A deep nest costs no stack.
#[test]
fn a_deep_class_is_scanned_to_its_end() {
    let depth = 150;
    let nest = |inner: &str| {
        let open: String = (0..depth).map(|at| format!("class C{at} {{ ")).collect();
        format!("{open}{inner}{}", "}".repeat(depth))
    };
    let arguments = |inner: &str| {
        format!(
            "class C {{ {}{inner}{} f; }}",
            "A<".repeat(depth),
            ">".repeat(depth)
        )
    };
    let texts = [
        nest("@Nullable A f;"),
        nest("A f;"),
        arguments("@Nullable B"),
        arguments("B"),
    ];
    assert_eq!(scan(&texts), [true, false, true, false]);
}
