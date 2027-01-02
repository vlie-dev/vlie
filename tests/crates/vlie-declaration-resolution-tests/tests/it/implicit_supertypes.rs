// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The supertypes a class has without writing them: `Object`, `Any` and the
//! roots of enums, records and annotations (REQ-6216).

use crate::common::ty;
use vlie_declaration_index::{
    ClassViewKey, kotlin_builtin_type_id, type_decl, type_decl_in, workspace_type_index,
};
use vlie_declaration_resolution::{
    resolved_interfaces, resolved_superclass, resolved_superclass_in, resolved_supertypes_complete,
};
use vlie_declaration_types::{DeclKind, SupertypeTypeArg};
use vlie_salsa::TestDb;

#[test]
fn java_class_without_extends_clause_implicitly_extends_object() {
    // JLS 8.1.4: a class with no `extends` clause implicitly extends
    // `Object`. Regression test: `superclass()` used to return `None`
    // for such a class unconditionally, so `Object`'s own methods
    // (`getClass`, `toString`, `equals`, ...) were unreachable through
    // an explicit receiver (`this.getClass()`) on the overwhelming
    // majority of real-world classes.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Standalone {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let object_id = index
        .lookup("java.lang", "Object")
        .first()
        .copied()
        .unwrap();

    let standalone = ty(db.db(), "", "Standalone");
    assert_eq!(resolved_superclass(db.db(), standalone), Some(object_id));
}

#[test]
fn java_object_itself_has_no_implicit_superclass() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();

    let object_decl = ty(db.db(), "java.lang", "Object");
    assert_eq!(resolved_superclass(db.db(), object_decl), None);
}

#[test]
fn java_interface_without_superinterfaces_has_object_as_implicit_supertype() {
    // JLS §4.10.2: if an interface has no direct superinterfaces, `Object`
    // is a direct supertype of it; §9.2 correspondingly gives it an
    // implicit abstract member for each public instance method of
    // `Object`. Without this the ancestor walk never reaches `Object`, so
    // an explicit-receiver `x.hashCode()` on an interface-typed value
    // found no member, fell through to lexically-visible candidates, and
    // misreported an arity mismatch against an unrelated same-named
    // static helper in the enclosing class — byte-buddy's
    // `describe(method).hashCode()` against its own `hashCode(Method)`.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("interface Bare {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let object_id = index
        .lookup("java.lang", "Object")
        .first()
        .copied()
        .unwrap();

    let bare = ty(db.db(), "", "Bare");
    assert_eq!(resolved_superclass(db.db(), bare), Some(object_id));
}

#[test]
fn java_interface_with_a_superinterface_reaches_object_through_it() {
    // §4.10.2 names `Object` a direct supertype only when there are no
    // direct superinterfaces; with one, the walk reaches `Object` through
    // that superinterface instead, so the implicit edge must not be added
    // here as well.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("interface Base {} interface Derived extends Base {}");
    db.seal_workspace();

    let derived = ty(db.db(), "", "Derived");
    assert_eq!(resolved_superclass(db.db(), derived), None);
}

#[test]
fn kotlin_interface_has_no_implicit_java_object_supertype() {
    // Kotlin's implicit root is `Any`, exactly as for a Kotlin class.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_kotlin("interface Bare");
    db.seal_workspace();

    let bare = ty(db.db(), "", "Bare");
    assert_eq!(resolved_superclass(db.db(), bare), None);
}

#[test]
fn kotlin_annotation_and_jvm_roots_use_the_requesting_view() {
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Enum {}");
    fixture.add_java("package java.lang; public class Record {}");
    fixture.add_kotlin("annotation class Mark\nclass C\nenum class Color { RED }\n@JvmRecord data class Point(val x: Int)");
    fixture.seal_workspace();
    let db = fixture.db();
    let annotation = ty(db, "", "Mark");
    assert_eq!(resolved_superclass(db, annotation), None);
    assert_eq!(
        resolved_interfaces(db, annotation).as_ref(),
        &[kotlin_builtin_type_id(db, "Annotation").unwrap()]
    );
    let index = workspace_type_index(db);
    for (name, root) in [("C", "Object"), ("Color", "Enum"), ("Point", "Record")] {
        let tid = index
            .types_in_package("")
            .iter()
            .find(|(n, _)| n.as_str() == name)
            .unwrap()
            .1;
        assert_eq!(
            resolved_superclass_in(
                db,
                vlie_declaration_index::ClassViewKey::of_file(db, java),
                tid
            )
            .unwrap()
            .fqn(db)
            .display(),
            format!("java.lang.{root}")
        );
    }
}

#[test]
fn kotlin_class_without_supertype_has_no_implicit_java_object_superclass() {
    // Kotlin's implicit root is `Any`, a distinct type with a smaller
    // member set than `java.lang.Object` — the implicit-Object fix must
    // not cross languages.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_kotlin("class Standalone");
    db.seal_workspace();

    let standalone = ty(db.db(), "", "Standalone");
    assert_eq!(
        resolved_superclass(db.db(), standalone),
        kotlin_builtin_type_id(db.db(), "Any")
    );
}

#[test]
fn java_enum_without_extends_clause_implicitly_extends_java_lang_enum() {
    // JLS 8.9: a Java `enum` implicitly extends `java.lang.Enum` (which
    // itself extends `Object`). Regression test: `superclass()` used to
    // return `None` unconditionally for an enum with no `extends`
    // clause (the only kind of clause `enum` syntax can ever have), so
    // `java.lang.Enum`'s inherited methods (`hashCode`, `equals`,
    // `toString`, ...) were unreachable through an explicit receiver on
    // an enum-typed value.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Enum {}");
    db.add_java("enum Origin { FOO, BAR }");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let enum_id = index.lookup("java.lang", "Enum").first().copied().unwrap();

    let origin = ty(db.db(), "", "Origin");
    assert_eq!(resolved_superclass(db.db(), origin), Some(enum_id));
}

#[test]
fn kotlin_enum_class_has_no_implicit_java_lang_enum_superclass() {
    // Kotlin's implicit enum root is `kotlin.Enum`, modeled elsewhere —
    // the Java-only fix must not cross languages.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Enum {}");
    db.add_kotlin("enum class Origin { FOO, BAR }");
    db.seal_workspace();

    let origin = ty(db.db(), "", "Origin");
    assert_eq!(
        resolved_superclass(db.db(), origin),
        kotlin_builtin_type_id(db.db(), "Enum")
    );
}

#[test]
fn class_without_superclass_or_interfaces_returns_none_and_empty() {
    let mut db = TestDb::new();
    db.add_java("class Standalone {}");
    db.seal_workspace();

    let decl = ty(db.db(), "", "Standalone");
    assert_eq!(resolved_superclass(db.db(), decl), None);
    assert!(resolved_interfaces(db.db(), decl).is_empty());
}

/// JLS 9.6 — every Java annotation type implicitly extends
/// `java.lang.annotation.Annotation`, even though its `@interface`
/// declaration has no `implements` clause in source. Without this, a
/// generic bound like `T extends Annotation` instantiated with a
/// concrete annotation type falsely failed its bound check.
#[test]
fn java_annotation_decl_implicitly_implements_annotation_interface() {
    let mut db = TestDb::new();
    db.add_java("package java.lang.annotation; public interface Annotation {}");
    db.add_java("@interface Foo {}");
    db.seal_workspace();

    let index = workspace_type_index(db.db());
    let annotation_id = index
        .lookup("java.lang.annotation", "Annotation")
        .first()
        .copied()
        .unwrap();

    let foo = ty(db.db(), "", "Foo");
    assert_eq!(
        type_decl(db.db(), foo).kind(db.db()),
        DeclKind::AnnotationDecl
    );
    let interfaces = resolved_interfaces(db.db(), foo);
    assert!(
        interfaces.contains(&annotation_id),
        "@interface Foo must implicitly implement java.lang.annotation.Annotation"
    );
}

#[test]
fn kotlin_enum_with_explicit_interface_retains_implicit_enum_superclass() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "interface Tagged { val tag: String }\n\
         enum class JavaVersion : Comparable<JavaVersion>, Tagged {\n\
             A, B;\n\
             override val tag: String get() = name\n\
         }",
    );
    db.seal_workspace();

    let version = ty(db.db(), "", "JavaVersion");
    let comparable = kotlin_builtin_type_id(db.db(), "Comparable").unwrap();
    let tagged = ty(db.db(), "", "Tagged");
    assert_eq!(
        resolved_superclass(db.db(), version),
        kotlin_builtin_type_id(db.db(), "Enum")
    );
    assert_eq!(
        resolved_interfaces(db.db(), version).as_ref(),
        &[comparable, tagged]
    );
    assert!(resolved_supertypes_complete(db.db(), version));
}

#[test]
fn kotlin_enum_with_unresolved_interface_retains_implicit_enum_superclass() {
    let mut db = TestDb::new();
    db.add_kotlin("enum class Broken : MissingInterface { A, B }");
    db.seal_workspace();

    let broken = ty(db.db(), "", "Broken");
    assert_eq!(
        resolved_superclass(db.db(), broken),
        kotlin_builtin_type_id(db.db(), "Enum")
    );
    assert!(resolved_interfaces(db.db(), broken).is_empty());
    assert!(!resolved_supertypes_complete(db.db(), broken));
}

#[test]
fn kotlin_enum_jvm_view_supplies_self_type_arg_for_java_lang_enum() {
    let mut fixture = TestDb::new();
    let (_, java) = fixture.add_java("package java.lang; public class Enum<E extends Enum<E>> {}");
    fixture.add_kotlin("enum class JavaVersion : Comparable<JavaVersion> { A, B }");
    fixture.seal_workspace();

    let db = fixture.db();
    let java_view = ClassViewKey::of_file(db, java);
    let java_enum = ty(db, "java.lang", "Enum");
    let version = ty(db, "", "JavaVersion");
    assert_eq!(
        resolved_superclass_in(db, java_view, version),
        Some(java_enum)
    );
    assert!(matches!(
        type_decl_in(db, java_view, version)
            .supertype_type_args(db, java_enum)
            .as_ref(),
        [SupertypeTypeArg::Concrete(arg, _, _)] if *arg == version
    ));
}
