// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whom a sealed class permits with no `permits` clause (JLS 8.1.6, 9.1.4).

use smol_str::SmolStr;
use vlie_item_tree::{ClassItem, MemberItem, implied_permits};

use super::{list, top_classes, tree};

fn find<'a>(classes: &[&'a ClassItem], path: &[&str]) -> Option<&'a ClassItem> {
    let (first, rest) = path.split_first()?;
    let found = classes
        .iter()
        .find(|c| c.name.as_ref().is_some_and(|n| n.as_str() == *first))?;
    if rest.is_empty() {
        return Some(found);
    }
    let nested: Vec<&ClassItem> = found
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Nested(nested) => Some(&**nested),
            _ => None,
        })
        .collect();
    find(&nested, rest)
}

/// What the class at the dotted `path` of `text` permits.
fn permits(text: &str, path: &str) -> String {
    let tree = tree(text);
    let path: Vec<&str> = path.split('.').collect();
    let class = find(&top_classes(&tree), &path);
    list(
        &class
            .unwrap_or_else(|| panic!("{path:?} in {text}"))
            .permits,
    )
}

#[track_caller]
fn check(cases: &[(&str, &str, &str)]) {
    for (text, path, expected) in cases {
        assert_eq!(permits(text, path), *expected, "{path} in {text}");
    }
}

#[test]
fn a_sealed_class_permits_its_direct_subtypes_in_order() {
    check(&[
        (
            "sealed class S {} final class B extends S {} final class A extends S {}",
            "S",
            "B, A",
        ),
        (
            "sealed interface S {} record R() implements S {} enum E implements S { A } non-sealed interface I extends S {}",
            "S",
            "R, E, I",
        ),
        // A subtype of a subtype is no direct one.
        (
            "sealed class S {} non-sealed class A extends S {} class B extends A {}",
            "S",
            "A",
        ),
        ("sealed class S {} class T {}", "S", ""),
        (
            "sealed interface S<T> {} final class A implements S<String> {}",
            "S",
            "A",
        ),
        (
            "sealed interface S {} final class A implements @X S {}",
            "S",
            "A",
        ),
        // A type argument is no supertype.
        (
            "sealed interface S {} class A extends B<S> {} class B<T> {}",
            "S",
            "",
        ),
        (
            "sealed interface S {} class O { static class M { final class A implements S {} } }",
            "S",
            "O.M.A",
        ),
    ]);
}

#[test]
fn a_repeated_supertype_permits_its_subtype_once() {
    check(&[(
        "sealed interface S {} final class A implements S, S {}",
        "S",
        "A",
    )]);
}

#[test]
fn a_written_permits_clause_stays() {
    check(&[
        (
            "sealed interface S permits A {} final class A implements S {} final class B implements S {}",
            "S",
            "A",
        ),
        ("class S {} class A extends S {}", "S", ""),
        ("non-sealed class S {} class A extends S {}", "S", ""),
    ]);
}

#[test]
fn an_enum_permits_only_with_a_constant_body() {
    check(&[
        ("enum E { A { } } class B extends E {}", "E", "B"),
        ("enum E { A } class B extends E {}", "E", ""),
    ]);
}

#[test]
fn a_class_without_a_name_neither_permits_nor_is_permitted() {
    check(&[(
        "sealed interface S {} class implements S {} final class A implements S {}",
        "S",
        "A",
    )]);
    let tree = tree("sealed interface {} final class A implements S {}");
    assert!(top_classes(&tree)[0].permits.is_empty());
}

#[test]
fn a_supertype_is_found_through_an_import_of_this_package() {
    let member = "class O { static class M { sealed interface S {} } }";
    for (import, supertype) in [
        ("import p.O.M.S;", "S"),
        ("import p.O.M;", "M.S"),
        ("import p.O.M.*;", "S"),
        ("import p.O.*;", "M.S"),
        ("import static p.O.M.S;", "S"),
        ("import static p.O.M;", "M.S"),
        ("import static p.O.M.*;", "S"),
        ("import static p.O.*;", "M.S"),
        ("import module p; import p.O.M.S;", "S"),
        ("import q.T; import p.O.M.*;", "S"),
        ("import q.*; import p.O.M.*;", "S"),
        ("", "p.O.M.S"),
        ("", "O.M.S"),
    ] {
        let text =
            format!("package p; {import} {member} final class A implements {supertype} {{}}");
        assert_eq!(permits(&text, "O.M.S"), "A", "{text}");
    }
}

#[test]
fn a_supertype_of_another_path_permits_nothing() {
    let member = "class O { static class M { sealed interface S {} } }";
    for (import, supertype) in [
        ("", "S"),
        ("", "M.S"),
        ("", "q.O.M.S"),
        ("", "p.M.S"),
        ("", "O.S"),
        ("", "p"),
        ("import q.O.M.S;", "S"),
        ("import static q.O.M.S;", "S"),
        ("import q.O.M.*;", "S"),
        ("import static q.O.M.*;", "S"),
        ("import p.O.M;", "S"),
        ("import p.X.*;", "S"),
        ("import p.O.M.*;", "T"),
        ("import module p;", "S"),
        // A single-type import wins over one on demand (JLS 6.4.1).
        ("import q.S; import p.O.M.*;", "S"),
        ("import static q.X.S; import p.O.M.*;", "S"),
    ] {
        let text =
            format!("package p; {import} {member} final class A implements {supertype} {{}}");
        assert_eq!(permits(&text, "O.M.S"), "", "{text}");
    }
}

#[test]
fn no_import_names_a_class_of_the_unnamed_package() {
    // JLS 7.5. javac 27 finds no package `O`, so the sealed interface has no
    // subclass.
    let member = "class O { sealed interface S {} }";
    for (import, supertype, expected) in [
        ("import O.S;", "S", ""),
        ("import O.*;", "S", ""),
        ("import static O.S;", "S", ""),
        ("", "O.S", "A"),
    ] {
        let text = format!("{import} {member} final class A implements {supertype} {{}}");
        assert_eq!(permits(&text, "O.S"), expected, "{text}");
    }
}

#[test]
fn implied_permits_reads_any_class_of_the_tree() {
    let tree = tree(
        "class S {} class A extends S {} class O { class B extends S {} } sealed class W permits X {} class X extends W {} class Y extends W {}",
    );
    let implied = |path: &str| {
        let path: Vec<SmolStr> = path.split('.').map(SmolStr::new).collect();
        list(&implied_permits(&tree, &path))
    };
    assert_eq!(implied("S"), "A, O.B", "a class that isn't sealed");
    assert_eq!(implied("W"), "X, Y", "past a written clause");
    assert_eq!(implied("A"), "");
    assert_eq!(implied("O.S"), "", "no class is at that path");
    assert_eq!(list(&implied_permits(&tree, &[])), "");
}

#[test]
fn a_cycle_does_not_make_permits_depend_on_an_unrelated_lookup() {
    let declarations = "interface Root { sealed interface Y {} }
        interface Other { interface X { sealed interface Y {} } }
        interface B extends C.X, Root {}
        interface C extends B.Y, Other {}";
    for probe in ["", "interface Probe extends B.Z {}"] {
        let source = format!("{probe} {declarations}");
        assert_eq!(permits(&source, "Root.Y"), "C", "{source}");
        assert_eq!(permits(&source, "Other.X.Y"), "", "{source}");
    }
}
