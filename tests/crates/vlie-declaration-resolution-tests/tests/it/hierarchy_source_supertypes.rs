// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The direct supertypes a source declaration of each kind has: what its
//! clauses name, what the language adds, and whether every clause resolved
//! (REQ-6216).

use crate::common::{anonymous, class, local, own_supertypes_line, supertypes_line, ty};
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{FileId, TestDb};

const JAVA_ROOTS: [&str; 4] = [
    "package java.lang; public class Object {}",
    "package java.lang; public abstract class Enum<E> {}",
    "package java.lang; public abstract class Record {}",
    "package java.lang.annotation; public interface Annotation {}",
];

const JAVA_TYPES: &str = "package p; class Base {} interface I {} interface J {}";
const KOTLIN_TYPES: &str = "package p\nopen class Base\ninterface I\ninterface J";

/// A Java workspace of the roots, `p.Base`, `p.I`, `p.J` and `source`.
fn java(source: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    for root in JAVA_ROOTS {
        db.add_java(root);
    }
    db.add_java(JAVA_TYPES);
    let (_, file) = db.add_java(source);
    db.seal_workspace();
    (db, file)
}

/// A Kotlin workspace of `p.Base`, `p.I`, `p.J` and `source`, over the
/// modeled Kotlin roots.
fn kotlin(source: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_TYPES);
    let (_, file) = db.add_kotlin(source);
    db.seal_workspace();
    (db, file)
}

#[test]
fn a_java_declaration_has_its_clauses_and_the_root_of_its_kind() {
    // JLS 8.1.4, 8.1.5, 8.9, 8.10, 9.1.3, 9.6, 4.10.2.
    for (source, expected) in [
        ("class C {}", "java.lang.Object"),
        ("class C extends Base {}", "p.Base"),
        ("class C implements J, I {}", "java.lang.Object p.J p.I"),
        ("class C extends Base implements I {}", "p.Base p.I"),
        ("class C<T> extends T {}", "- ?"),
        ("class C extends Missing {}", "- ?"),
        ("class C extends Missing implements I {}", "- p.I ?"),
        ("class C implements Missing {}", "java.lang.Object ?"),
        (
            "class C implements I, Missing, J {}",
            "java.lang.Object p.I p.J ?",
        ),
        ("interface C {}", "java.lang.Object"),
        ("interface C extends J, I {}", "- p.J p.I"),
        ("interface C extends Missing {}", "- ?"),
        ("enum C { A }", "java.lang.Enum"),
        ("enum C implements I { A }", "java.lang.Enum p.I"),
        ("record C(int x) {}", "java.lang.Record"),
        ("record C(int x) implements J {}", "java.lang.Record p.J"),
        ("@interface C {}", "- java.lang.annotation.Annotation"),
    ] {
        let (db, file) = java(&format!("package p; {source}"));
        let db = db.db();
        assert_eq!(
            own_supertypes_line(db, file, ty(db, "p", "C")),
            expected,
            "{source}"
        );
    }
}

#[test]
fn a_java_declaration_without_a_platform_states_no_missing_clause() {
    // The root is unknown, and no clause the source writes is.
    for source in [
        "class C {}",
        "interface C {}",
        "enum C { A }",
        "record C(int x) {}",
        "@interface C {}",
    ] {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        let file = sf.file_id(db);
        assert_eq!(
            own_supertypes_line(db, file, ty(db, "", "C")),
            "-",
            "{source}"
        );
    }
}

#[test]
fn only_the_root_itself_has_no_root() {
    let mut db = TestDb::new();
    for root in JAVA_ROOTS {
        db.add_java(root);
    }
    db.add_java("package p; public class Object {} class Enum {} class Record {}");
    db.add_kotlin("package p.k\nopen class Any\nopen class Enum");
    db.add_kotlin("package kotlin\nopen class Any\nabstract class Enum<E>");
    db.seal_workspace();
    let db = db.db();
    for (path, expected) in [
        ("java.lang.Object", "-"),
        ("java.lang.Enum", "java.lang.Object"),
        ("java.lang.Record", "java.lang.Object"),
        ("p.Object", "java.lang.Object"),
        ("p.Enum", "java.lang.Object"),
        ("kotlin.Any", "-"),
        ("kotlin.Enum", "kotlin.Any"),
        ("p.k.Any", "kotlin.Any"),
        ("p.k.Enum", "kotlin.Any"),
    ] {
        assert_eq!(
            supertypes_line(db, ClassViewKey::POOL, class(db, path)),
            expected,
            "{path}"
        );
    }
}

#[test]
fn a_kotlin_declaration_tells_its_superclass_by_kind_and_not_by_place() {
    for (source, expected) in [
        ("class C", "kotlin.Any"),
        ("class C : Base()", "p.Base"),
        ("class C : I, Base(), J", "p.Base p.I p.J"),
        ("class C : I, J", "kotlin.Any p.I p.J"),
        ("class C : Missing()", "- ?"),
        ("class C : I, Missing", "- p.I ?"),
        ("class C : Missing, Base()", "p.Base ?"),
        ("class C<T> : T", "- ?"),
        ("interface C", "-"),
        ("interface C : J, I", "- p.J p.I"),
        ("fun interface C : I { fun f() }", "- p.I"),
        ("enum class C { A }", "kotlin.Enum"),
        ("enum class C : I { A }", "kotlin.Enum p.I"),
        ("enum class C : I, Missing { A }", "kotlin.Enum p.I ?"),
        ("annotation class C", "- kotlin.Annotation"),
        ("object C : Base(), I", "p.Base p.I"),
        ("object C", "kotlin.Any"),
        ("@JvmInline value class C(val x: Int) : I", "kotlin.Any p.I"),
        ("class C : () -> Unit", "kotlin.Any kotlin.Function0"),
        (
            "class C : Base(), I.(String) -> Unit",
            "p.Base kotlin.Function2",
        ),
    ] {
        let (db, file) = kotlin(&format!("package p\n{source}"));
        let db = db.db();
        assert_eq!(
            own_supertypes_line(db, file, ty(db, "p", "C")),
            expected,
            "{source}"
        );
    }
}

#[test]
fn a_kotlin_class_read_from_java_has_the_roots_of_its_class_file() {
    let mut db = TestDb::new();
    for root in JAVA_ROOTS {
        db.add_java(root);
    }
    let (_, java) = db.add_java("package p; class Reader {}");
    db.add_kotlin(KOTLIN_TYPES);
    db.add_kotlin(
        "package p\nclass Plain\nclass Derived : I, Base()\nobject Single\n\
         enum class Choice : J { A }\nannotation class Mark\ninterface Bare\ninterface Sub : I\n\
         class Broken : Missing()\nclass Outer { class Nested\n companion object }",
    );
    db.seal_workspace();
    let db = db.db();
    let from_java = ClassViewKey::of_file(db, java);
    for (path, jvm, declared) in [
        ("p.Plain", "java.lang.Object", "kotlin.Any"),
        ("p.Derived", "p.Base p.I", "p.Base p.I"),
        ("p.Single", "java.lang.Object", "kotlin.Any"),
        ("p.Choice", "java.lang.Enum p.J", "kotlin.Enum p.J"),
        (
            "p.Mark",
            "- java.lang.annotation.Annotation",
            "- kotlin.Annotation",
        ),
        ("p.Bare", "java.lang.Object", "-"),
        ("p.Sub", "- p.I", "- p.I"),
        ("p.Broken", "- ?", "- ?"),
        ("p.Outer.Nested", "java.lang.Object", "kotlin.Any"),
        ("p.Outer.Companion", "java.lang.Object", "kotlin.Any"),
    ] {
        let class = class(db, path);
        assert_eq!(supertypes_line(db, from_java, class), jvm, "{path} in Java");
        assert_eq!(
            supertypes_line(db, from_java.declared(), class),
            declared,
            "{path} as declared"
        );
    }
}

#[test]
fn a_file_facade_has_the_superclass_of_its_class_file_alone() {
    let mut db = TestDb::new();
    for root in JAVA_ROOTS {
        db.add_java(root);
    }
    let (_, java) = db.add_java("package p; class Reader {}");
    db.add_file_at(
        "p/Tools.kt",
        "package p\nfun f() {}",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java);
    let facade = vlie_declaration_index::resolve_type_id_in_view(db, view, "p", "ToolsKt")
        .expect("the facade of Tools.kt");
    assert_eq!(supertypes_line(db, view, facade), "java.lang.Object");
}

#[test]
fn a_class_nobody_declares_has_no_supertypes_and_none_resolved() {
    let (db, file) = java("package p; class C {}");
    let db = db.db();
    let missing = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(file),
        vlie_salsa::FqName::new("p".into(), Box::new(["Missing".into()])),
    );
    assert_eq!(own_supertypes_line(db, file, missing), "- ?");
    let no_file = vlie_salsa::TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(FileId::new(999)),
        vlie_salsa::FqName::new("p".into(), Box::new(["C".into()])),
    );
    assert_eq!(
        supertypes_line(db, ClassViewKey::POOL, no_file),
        "- ?",
        "a class of a file nobody added"
    );
}

#[test]
fn a_java_class_declared_in_a_body_has_the_root_of_its_kind() {
    let mut db = TestDb::new();
    for root in JAVA_ROOTS {
        db.add_java(root);
    }
    db.add_java(JAVA_TYPES);
    let (sf, file) = db.add_java(
        "package p; class Host { void f() {
           class Plain {}
           class Both extends Base implements J, I {}
           class Broken extends Missing implements I {}
           class Lost implements Missing {}
           interface Bare {}
           interface Sub extends I {}
           enum Choice implements J { ONE { void g() {} } }
           record Pair(int x) implements I {}
           class Holder { class Inner extends Base {} static class Nested {} }
         } }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("Plain", "java.lang.Object"),
        ("Both", "p.Base p.J p.I"),
        ("Broken", "- p.I ?"),
        ("Lost", "java.lang.Object ?"),
        ("Bare", "java.lang.Object"),
        ("Sub", "- p.I"),
        ("Choice", "java.lang.Enum p.J"),
        ("Pair", "java.lang.Record p.I"),
        ("Inner", "p.Base"),
        ("Nested", "java.lang.Object"),
    ] {
        assert_eq!(
            own_supertypes_line(db, file, local(db, sf, name)),
            expected,
            "{name}"
        );
    }
    let constant = anonymous(
        db,
        sf,
        vlie_hir_queries::AnonymousClassInfo::is_enum_constant_body,
    );
    assert_eq!(
        vlie_declaration_resolution::resolved_superclass(db, constant),
        Some(local(db, sf, "Choice")),
        "the body of a constant extends its own enum, a local one too"
    );
}

#[test]
fn a_kotlin_class_declared_in_a_body_has_the_root_of_its_kind() {
    let mut db = TestDb::new();
    db.add_kotlin(KOTLIN_TYPES);
    let (sf, file) = db.add_kotlin(
        "package p\nfun f() {
           class Plain
           class Both : I, Base(), J
           class Faces : I, J
           class Broken : I, Missing()
           val o = object : J, Base() {}
         }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("Plain", "kotlin.Any"),
        ("Both", "p.Base p.I p.J"),
        ("Faces", "kotlin.Any p.I p.J"),
        ("Broken", "- p.I ?"),
    ] {
        assert_eq!(
            own_supertypes_line(db, file, local(db, sf, name)),
            expected,
            "{name}"
        );
    }
    let object = anonymous(db, sf, |_| true);
    assert_eq!(own_supertypes_line(db, file, object), "p.Base p.J");
}

#[test]
fn an_enum_constant_with_a_body_extends_its_enum_whatever_the_enum_declares() {
    // JLS 8.9.1, and kotlinc: the class of the entry `ONE` is a subclass of
    // the enum around it, not of a member class that has the enum's name.
    for (is_java, source) in [
        (true, "enum Choice { ONE { void g() {} }; }"),
        (false, "enum class Choice { ONE { fun g() {} }; }"),
        (
            false,
            "enum class Choice { ONE { fun g() {} }; open class Choice }",
        ),
        (
            false,
            "class Choice\nclass O { enum class Choice { ONE { fun g() {} } } }",
        ),
    ] {
        let (mut db, file) = if is_java {
            TestDb::single_java(source)
        } else {
            TestDb::single_kotlin(source)
        };
        db.seal_workspace();
        let db = db.db();
        let expected = if source.contains("class O") {
            "O.Choice"
        } else {
            "Choice"
        };
        let entry = anonymous(db, file, |_| true);
        assert_eq!(
            own_supertypes_line(db, file.file_id(db), entry),
            expected,
            "{source}"
        );
    }
}

#[test]
fn an_anonymous_java_class_implements_an_interface_and_extends_a_class() {
    // JLS 15.9.5: the class of `new I() {}` extends `Object` and implements `I`.
    for (creation, expected) in [
        ("new Base() {}", "p.Base"),
        ("new I() {}", "java.lang.Object p.I"),
        (
            "new java.lang.annotation.Annotation() {}",
            "java.lang.Object java.lang.annotation.Annotation",
        ),
        ("new Missing() {}", "- ?"),
        ("new Outer().new Inner() {}", "- ?"),
    ] {
        let (db, file) = java(&format!(
            "package p; class Outer {{ class Inner {{}} }} \
             class Host {{ Object field = {creation}; }}"
        ));
        let sf = vlie_salsa::Db::lookup_file(db.db(), file).expect("the added file");
        let db = db.db();
        assert_eq!(
            own_supertypes_line(db, file, anonymous(db, sf, |_| true)),
            expected,
            "{creation}"
        );
    }
}

#[test]
fn classes_that_extend_each_other_keep_the_edges_their_clauses_name() {
    // JLS 8.1.4 makes the cycle an error, which the check of the hierarchy
    // reports from these edges, so none is dropped.
    for (source, edges) in [
        ("class A extends A {}", &[("A", "A")][..]),
        (
            "class A extends B {} class B extends A {}",
            &[("A", "B"), ("B", "A")],
        ),
        (
            "class A extends B {} class B extends C {} class C extends A {}",
            &[("A", "B"), ("B", "C"), ("C", "A")],
        ),
        (
            "interface A extends B {} interface B extends A {}",
            &[("A", "- B"), ("B", "- A")],
        ),
        (
            "class A { class In extends A {} }",
            &[("A", "-"), ("A.In", "A")],
        ),
        (
            "class A extends A.In { static class In {} }",
            &[("A", "A.In"), ("A.In", "-")],
        ),
    ] {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let db = db.db();
        for (name, expected) in edges {
            assert_eq!(
                own_supertypes_line(db, sf.file_id(db), class(db, name)),
                *expected,
                "{name} in {source}"
            );
        }
    }
}

#[test]
fn a_cycle_of_clauses_gives_one_answer_whichever_class_is_asked_first() {
    // The name `In` of each class is a member type of the other, so each
    // question runs through the other's answer.
    let sources = [
        "package p; public class A extends B.In { public static class In {} }",
        "package p; public class B extends A.In { public static class In {} }",
        "package p; import static p.D.*; public class C extends Hidden {}",
        "package p; import static p.C.*; public class D extends Hidden {}",
    ];
    let names = ["A", "B", "C", "D"];
    let expected = ["p.B.In", "p.A.In", "- ?", "- ?"];
    for first in 0..names.len() {
        let mut db = TestDb::new();
        let files: Vec<FileId> = sources.iter().map(|text| db.add_java(text).1).collect();
        db.seal_workspace();
        let db = db.db();
        for step in 0..names.len() {
            let at = (first + step) % names.len();
            assert_eq!(
                own_supertypes_line(db, files[at], ty(db, "p", names[at])),
                expected[at],
                "{} after starting with {}",
                names[at],
                names[first]
            );
        }
    }
}

#[test]
fn an_edit_that_ends_a_cycle_gives_the_answer_of_a_fresh_database() {
    let cyclic = "package p; public class A extends B.In {}";
    let plain = "package p; public class A { public static class In {} }";
    let other = "package p; public class B extends A.In {}";
    let mut db = TestDb::new();
    let (a, a_file) = db.add_java(cyclic);
    let (_, b_file) = db.add_java(other);
    db.seal_workspace();
    for (text, of_a, of_b) in [
        (cyclic, "- ?", "- ?"),
        (plain, "-", "p.A.In"),
        (cyclic, "- ?", "- ?"),
    ] {
        db.set_file_text(a, text);
        let db = db.db();
        assert_eq!(own_supertypes_line(db, a_file, ty(db, "p", "A")), of_a);
        assert_eq!(own_supertypes_line(db, b_file, ty(db, "p", "B")), of_b);
    }
}
