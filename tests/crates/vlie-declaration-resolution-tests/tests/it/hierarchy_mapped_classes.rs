// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin class that a Java class of the platform is as well to Kotlin
//! code, and the type parameters a class in a body reads its supertypes with.

use crate::common::{class, local, shown};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_resolution::{kotlin_side, mapped_kotlin_class, members_over_type_closure};
use vlie_salsa::TestDb;

/// A workspace that declares some platform classes and the Kotlin ones they
/// are mapped to.
fn mapped() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("package java.util; public interface List<E> {}");
    db.add_java("package java.util; public interface Map<K, V> { interface Entry<K, V> {} }");
    db.add_java("package java.util; public class Random {}");
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public interface CharSequence {}");
    db.add_java("package other; public interface List<E> {}");
    db.add_kotlin(
        "package kotlin.collections
         interface MutableList<E>
         interface MutableMap<K, V> { interface MutableEntry<K, V> }",
    );
    db.seal_workspace();
    db
}

#[test]
fn a_mapped_java_class_is_a_kotlin_class_to_kotlin_code() {
    let db = mapped();
    let db = db.db();
    for (java, expected) in [
        ("java.util.List", "kotlin.collections.MutableList"),
        ("java.util.Map", "kotlin.collections.MutableMap"),
        (
            "java.util.Map.Entry",
            "kotlin.collections.MutableMap.MutableEntry",
        ),
        // Every type is an `Any`, so `Object` has no Kotlin side.
        ("java.lang.Object", "-"),
        ("java.util.Random", "-"),
        ("other.List", "-"),
        // No library declares `kotlin.CharSequence` here.
        ("java.lang.CharSequence", "-"),
        ("kotlin.collections.MutableList", "-"),
    ] {
        let java_class = class(db, java);
        let side = kotlin_side(db, ClassViewKey::POOL, java_class);
        assert_eq!(shown(db, side), expected, "{java}");
        assert_eq!(
            kotlin_side(db, ClassViewKey::POOL.jvm(), java_class),
            None,
            "{java} read as a class file"
        );
    }
}

#[test]
fn a_mapped_name_is_a_package_then_a_class_then_its_member_classes() {
    let db = mapped();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let find = |mapped: &str| {
        let mut asked = None;
        let found = mapped_kotlin_class(db, view, mapped, |package, name| {
            asked = Some(format!("{package}/{name}"));
            vlie_declaration_index::resolve_type_id(db, package, name)
        });
        (shown(db, found), asked.unwrap_or_default())
    };
    for (mapped, expected, asked) in [
        (
            "kotlin.collections.MutableMap",
            "kotlin.collections.MutableMap",
            "kotlin.collections/MutableMap",
        ),
        (
            "kotlin.collections.MutableMap.MutableEntry",
            "kotlin.collections.MutableMap.MutableEntry",
            "kotlin.collections/MutableMap",
        ),
        (
            "kotlin.collections.MutableMap.Missing",
            "-",
            "kotlin.collections/MutableMap",
        ),
        ("kotlin.Missing.MutableEntry", "-", "kotlin/Missing"),
        ("Unpackaged", "-", "/Unpackaged"),
        ("kotlin.collections", "-", ""),
        ("", "-", ""),
    ] {
        assert_eq!(
            find(mapped),
            (expected.to_owned(), asked.to_owned()),
            "{mapped:?}"
        );
    }
}

/// How many methods `m` the local class `L` of `source` has: one when its own
/// overrides the inherited one, two when the two are overloads.
fn methods_of_l(is_java: bool, source: &str) -> usize {
    let (mut db, file) = if is_java {
        TestDb::single_java(source)
    } else {
        TestDb::single_kotlin(source)
    };
    db.seal_workspace();
    let db = db.db();
    members_over_type_closure(db, local(db, file, "L"), "m", file.file_id(db)).len()
}

#[test]
fn a_java_class_in_a_body_reads_the_bound_of_the_nearest_type_variable() {
    let types = "class A {} class B {} interface I<X> { void m(X x); }";
    for (body, expected) in [
        ("class H<T extends A> { void f() { @ } }", [1, 2]),
        ("class H { <T extends A> void f() { @ } }", [1, 2]),
        ("class H { <T extends A> H() { @ } }", [1, 2]),
        (
            "class H<T extends B> { <T extends A> void f() { @ } }",
            [1, 2],
        ),
        (
            "class H<T extends A> { <T extends B> void f() { @ } }",
            [2, 1],
        ),
        // Through the bodies further out.
        (
            "class H { <T extends A> void f() { class M { void g() { @ } } } }",
            [1, 2],
        ),
        (
            "class H { <T extends A> void f() { class M<T extends B> { void g() { @ } } } }",
            [2, 1],
        ),
        (
            "class H { void f() { class M<T extends B> { <T extends A> void g() { @ } } } }",
            [1, 2],
        ),
        (
            "class H { <T extends A> void f() { new Object() { void g() { @ } }; } }",
            [1, 2],
        ),
    ] {
        for (param, expected) in ["A", "B"].iter().zip(expected) {
            let class = format!("class L implements I<T> {{ public void m({param} x) {{}} }}");
            let source = format!("{types} {}", body.replace('@', &class));
            assert_eq!(methods_of_l(true, &source), expected, "{source}");
        }
    }
}

#[test]
fn a_kotlin_class_in_a_body_reads_the_bound_of_the_nearest_captured_parameter() {
    let types = "open class A\nopen class B\ninterface I<X> { fun m(x: X) }\n";
    for (body, expected) in [
        ("class H<T : A> { fun f() { @ } }", [1, 2]),
        ("fun <T : A> f() { @ }", [1, 2]),
        ("val <T : A> List<T>.p: Int get() { @\n return 0 }", [1, 2]),
        (
            "class H { val <T : A> List<T>.p: Int get() { @\n return 0 } }",
            [1, 2],
        ),
        (
            "fun f() { object { val <T : A> List<T>.p: Int get() { @\n return 0 } } }",
            [1, 2],
        ),
        ("class H<T : A> { inner class N { fun f() { @ } } }", [1, 2]),
        ("class H<T : B> { fun <T : A> f() { @ } }", [1, 2]),
    ] {
        for (param, expected) in ["A", "B"].iter().zip(expected) {
            let class = format!("abstract class L : I<T> {{ fun m(x: {param}) {{}} }}");
            let source = format!("{types}{}", body.replace('@', &class));
            assert_eq!(methods_of_l(false, &source), expected, "{source}");
        }
    }
    // A nested class captures no parameter, so `T` is the file's class.
    for (param, expected) in [("A", 2), ("T", 1)] {
        let source = format!(
            "{types}class T\nclass H<T : A> {{ class N {{ fun f() {{ \
             abstract class L : I<T> {{ fun m(x: {param}) {{}} }} }} }} }}"
        );
        assert_eq!(methods_of_l(false, &source), expected, "{source}");
    }
}
