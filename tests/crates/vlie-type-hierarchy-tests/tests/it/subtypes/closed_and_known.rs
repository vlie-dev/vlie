// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `known_subtypes`, closed flags, and library classpath subtype discovery.

use super::*;

#[test]
fn final_sealed_and_private_java_types_are_closed() {
    closed_flags(
        Language::Java,
        "package p;\nfinal class Final {}\nclass Open {}\nabstract class Abstract {}\n\
         sealed interface Sealed permits Only {}\nfinal class Only implements Sealed {}\n\
         interface Shape {}\nrecord Pair() {}\nenum Plain { ONE }\nenum Bodied { ONE { } }\n\
         @interface Mark {}\n",
        &[
            ("Final", true),
            ("Open", false),
            ("Abstract", false),
            ("Sealed", true),
            ("Shape", false),
            ("Pair", true),
            ("Plain", true),
            ("Bodied", true),
            ("Mark", false),
        ],
    );
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/A.java",
        "package p; class A { private static class Hidden {} static class Sub extends Hidden {} }",
        Language::Java,
    );
    db.seal_workspace();
    let found = known_subtypes(db.db(), source_in(db.db(), file, "p", &["A", "Hidden"]));
    assert!(found.closed);
    assert_eq!(names(db.db(), &found.workspace), ["A.Sub"]);
}

#[test]
fn a_kotlin_class_is_closed_unless_it_is_open() {
    closed_flags(
        Language::Kotlin,
        "package p\nclass Final\nopen class Open\nabstract class Abstract\n\
         sealed class Sealed\ninterface Shape\nobject Single\ndata class Pair(val a: Int)\n\
         private open class Hidden\nannotation class Mark\n",
        &[
            ("Final", true),
            ("Open", false),
            ("Abstract", false),
            ("Sealed", true),
            ("Shape", false),
            ("Single", true),
            ("Pair", true),
            ("Hidden", true),
            ("Mark", false),
        ],
    );
}

#[test]
fn named_anonymous_and_local_classes_are_workspace_subtypes() {
    for (language, path, text) in [
        (
            Language::Java,
            "p/A.java",
            "package p; class Base {} class Sub extends Base {}\n\
             class User { void f() { class Local extends Base {} Object o = new Base() {}; } }",
        ),
        (
            Language::Kotlin,
            "p/A.kt",
            "package p\nopen class Base\ntypealias Alias = Base\nclass Sub : Alias()\n\
             fun f() { class Local : Base(); val o = object : Base() {} }\n",
        ),
    ] {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let found = known_subtypes(db.db(), source(db.db(), file, "Base"));
        assert_eq!(found.workspace.len(), 3, "{language:?}");
        assert!(found.classpath.is_empty());
        let named = names(db.db(), &found.workspace);
        for expected in ["Local", "Sub"] {
            assert!(
                named.iter().any(|n| n == expected),
                "{language:?}: {named:?}"
            );
        }
    }
}

#[test]
fn a_library_subtype_comes_from_its_stub() {
    let mut db = with_library(&[
        (
            "lib/Base",
            class_file("lib/Base", "java/lang/Object", PUBLIC, &[]),
        ),
        ("lib/Sub", class_file("lib/Sub", "lib/Base", FINAL, &[])),
        (
            "lib/Unused",
            class_file("lib/Unused", "lib/Base", PUBLIC, &[]),
        ),
    ]);
    let (_, file) = db.add_file_at(
        "p/A.java",
        "package p; import lib.Sub; class A extends lib.Base {}",
        Language::Java,
    );
    db.seal_workspace();
    let base = library(db.db(), "Base");
    assert_eq!(
        direct_supertypes(db.db(), ClassViewKey::POOL, source(db.db(), file, "A")),
        [base]
    );
    let found = known_subtypes(db.db(), base);
    assert_eq!(names(db.db(), &found.workspace), ["A"]);
    assert_eq!(names(db.db(), &found.classpath), ["Sub"]);
    assert!(!found.closed);
    assert!(known_subtypes(db.db(), library(db.db(), "Sub")).closed);
}

/// A sealed library class lists the classes it permits, imported or not. One
/// the workspace declares is a workspace subtype only.
#[test]
fn a_sealed_library_class_lists_what_it_permits() {
    let mut db = with_library(&[
        (
            "lib/Sealed",
            class_file(
                "lib/Sealed",
                "java/lang/Object",
                PUBLIC,
                &["lib/Only", "lib/Shadowed"],
            ),
        ),
        ("lib/Only", class_file("lib/Only", "lib/Sealed", FINAL, &[])),
        (
            "lib/Shadowed",
            class_file("lib/Shadowed", "lib/Sealed", FINAL, &[]),
        ),
    ]);
    db.add_file_at(
        "lib/Shadowed.java",
        "package lib; public final class Shadowed extends Sealed {}",
        Language::Java,
    );
    db.seal_workspace();
    let found = known_subtypes(db.db(), library(db.db(), "Sealed"));
    assert_eq!(names(db.db(), &found.workspace), ["Shadowed"]);
    assert_eq!(names(db.db(), &found.classpath), ["Only"]);
    assert!(found.closed);
}

/// Kotlin compiles a sealed class for Java 8 as an abstract one with no
/// `PermittedSubclasses`, so `known_subtypes` treats it as open.
#[test]
fn a_sealed_library_class_without_a_permitted_list_is_open() {
    let mut db = with_library(&[
        (
            "lib/KotlinSealed",
            kotlin_sealed_class_file("lib/KotlinSealed", &["lib/KotlinSub"]),
        ),
        (
            "lib/KotlinSub",
            class_file("lib/KotlinSub", "lib/KotlinSealed", FINAL, &[]),
        ),
    ]);
    db.seal_workspace();
    let sealed = library(db.db(), "KotlinSealed");
    let decl = vlie_declaration_index::type_decl_in(db.db(), ClassViewKey::POOL, sealed);
    assert_eq!(decl.kind(db.db()), DeclKind::Class);
    assert_eq!(
        decl.modifiers(db.db()),
        Modifiers::ABSTRACT | Modifiers::SEALED
    );
    assert!(decl.permitted_subtypes(db.db()).is_none());
    let info = decl.kotlin_class_info().expect("decoded @kotlin.Metadata");
    assert!(!info.metadata_undecoded);
    assert_eq!(
        info.sealed_subclasses,
        [SmolStr::new_static("lib.KotlinSub")]
    );
    assert!(!known_subtypes(db.db(), sealed).closed);
}

#[test]
fn a_private_interface_is_open() {
    for (language, path, text) in [
        (
            Language::Java,
            "p/A.java",
            "package p; class A { private interface Hidden {} }",
        ),
        (
            Language::Kotlin,
            "p/A.kt",
            "package p\nclass A { private interface Hidden }\n",
        ),
    ] {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let hidden = source_in(db.db(), file, "p", &["A", "Hidden"]);
        assert!(!known_subtypes(db.db(), hidden).closed, "{language:?}");
    }
}

#[test]
fn an_anonymous_class_is_closed_and_builds_no_index() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (_, file) = db.add_file_at(
        "p/A.java",
        "package p; class Base {} class User { Object o = new Base() {}; }",
        Language::Java,
    );
    db.seal_workspace();
    let anonymous = known_subtypes(db.db(), source(db.db(), file, "Base")).workspace[0];
    *logs.lock() = Some(Vec::new());
    let found = known_subtypes(db.db(), anonymous);
    assert!(found.closed);
    assert!(found.workspace.is_empty() && found.classpath.is_empty());
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter()
            .any(|e| e.contains("workspace_named_subtypes(") || e.contains("classpath_subtypes(")),
        "{ran:#?}"
    );
}

#[test]
fn editing_a_method_body_runs_the_query_no_more() {
    let text = "package p; class Base {} class Sub extends Base {}\n\
                class User { Object f() { return new Base() {}; } }";
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (handle, file) = db.add_file_at("p/A.java", text, Language::Java);
    db.seal_workspace();
    let count = |db: &TestDb| {
        known_subtypes(db.db(), source(db.db(), file, "Base"))
            .workspace
            .len()
    };
    assert_eq!(count(&db), 2);
    db.set_file_text(
        handle,
        &text.replace("return new", "int added = 1; return new"),
    );
    *logs.lock() = Some(Vec::new());
    assert_eq!(count(&db), 2);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|event| event.contains("known_subtypes(")),
        "{ran:#?}"
    );
}

/// A constant with a body is an anonymous subclass of its enum.
#[test]
fn an_enum_constant_body_is_a_subtype_of_its_enum() {
    for (language, path, text) in [
        (
            Language::Java,
            "p/A.java",
            "package p; enum Bodied { ONE { }, TWO }",
        ),
        (
            Language::Kotlin,
            "p/A.kt",
            "package p\nenum class Bodied { ONE { }, TWO }\n",
        ),
    ] {
        let mut db = TestDb::new();
        let (_, file) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let found = known_subtypes(db.db(), source(db.db(), file, "Bodied"));
        assert_eq!(found.workspace.len(), 1, "{language:?}");
    }
}

#[test]
fn an_expect_kotlin_class_is_not_closed() {
    closed_flags(
        Language::Kotlin,
        "package p\n\
         expect class Platform\n\
         expect sealed class SealedPlatform\n\
         expect enum class EnumPlatform\n\
         expect object SinglePlatform\n",
        &[
            ("Platform", false),
            ("SealedPlatform", false),
            ("EnumPlatform", false),
            ("SinglePlatform", false),
        ],
    );
}

#[test]
fn duplicate_superinterfaces_do_not_produce_duplicate_subtypes() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/A.java",
        "package p;\ninterface Dup {}\nclass Impl implements Dup, Dup {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let found = known_subtypes(db.db(), source(db.db(), file, "Dup"));
    assert_eq!(names(db.db(), &found.workspace), ["Impl"]);
}

#[test]
fn java_sealed_with_incomplete_or_unresolvable_permits_is_open() {
    closed_flags(
        Language::Java,
        "package p;\n\
         sealed interface IncompleteIface permits Known, Missing {}\n\
         final class Known implements IncompleteIface {}\n\
         sealed class IncompleteClass permits KnownSub, GhostSub {}\n\
         final class KnownSub extends IncompleteClass {}\n\
         sealed class SelfPermit permits SelfPermit {}\n\
         sealed class ImplicitSealed {}\n\
         final class ImplicitSub extends ImplicitSealed {}\n",
        &[
            ("IncompleteIface", false),
            ("IncompleteClass", false),
            ("SelfPermit", false),
            ("ImplicitSealed", true),
        ],
    );

    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/Outer.java",
        "package p; class Outer { private abstract static class PrivAbs {} }",
        Language::Java,
    );
    db.seal_workspace();
    assert!(
        known_subtypes(
            db.db(),
            source_in(db.db(), file, "p", &["Outer", "PrivAbs"])
        )
        .closed
    );
}

#[test]
fn kotlin_companion_object_sealed_interface_and_enums_closed_flags() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "p/Kinds.kt",
        "package p\n\
         sealed interface SealedIface\n\
         enum class PlainEnum { A, B }\n\
         enum class BodiedEnum { A { }, B }\n\
         private abstract class PrivAbs\n\
         expect sealed interface ExpectSealedIface\n\
         class Host { companion object }\n\
         class NamedHost { companion object Factory }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let db = db.db();

    for (path, expected_closed) in [
        (&["SealedIface"][..], true),
        (&["PlainEnum"][..], true),
        (&["BodiedEnum"][..], true),
        (&["PrivAbs"][..], true),
        (&["ExpectSealedIface"][..], false),
        (&["Host", "Companion"][..], true),
        (&["NamedHost", "Factory"][..], true),
    ] {
        assert_eq!(
            known_subtypes(db, source_in(db, file, "p", path)).closed,
            expected_closed,
            "{path:?}"
        );
    }
}

#[test]
fn library_class_closed_flags_cover_all_bytecode_kinds_and_non_final_enum_is_open() {
    let mut db = with_library(&[
        (
            "lib/OpenClass",
            class_file("lib/OpenClass", "java/lang/Object", PUBLIC, &[]),
        ),
        (
            "lib/FinalClass",
            class_file("lib/FinalClass", "java/lang/Object", FINAL, &[]),
        ),
        (
            "lib/AbstractClass",
            class_file("lib/AbstractClass", "java/lang/Object", ABSTRACT, &[]),
        ),
        (
            "lib/Iface",
            class_file("lib/Iface", "java/lang/Object", INTERFACE, &[]),
        ),
        (
            "lib/SealedIface",
            class_file(
                "lib/SealedIface",
                "java/lang/Object",
                INTERFACE,
                &["lib/SealedImpl"],
            ),
        ),
        (
            "lib/SealedImpl",
            class_file_with_interfaces(
                "lib/SealedImpl",
                "java/lang/Object",
                &["lib/SealedIface"],
                FINAL,
                &[],
            ),
        ),
        (
            "lib/Mark",
            class_file("lib/Mark", "java/lang/Object", ANNOTATION, &[]),
        ),
        (
            "lib/PointRecord",
            class_file("lib/PointRecord", "java/lang/Record", FINAL, &[]),
        ),
        (
            "lib/PlainEnum",
            class_file("lib/PlainEnum", "java/lang/Enum", ENUM_FINAL, &[]),
        ),
        // Per SPC-0280, a compiled library enum without ACC_FINAL is open because its
        // constant-specific subclasses are not enumerated by the stub.
        (
            "lib/BodiedEnum",
            class_file("lib/BodiedEnum", "java/lang/Enum", ENUM_NON_FINAL, &[]),
        ),
        (
            "lib/AbstractBodiedEnum",
            class_file(
                "lib/AbstractBodiedEnum",
                "java/lang/Enum",
                ENUM_ABSTRACT,
                &[],
            ),
        ),
    ]);
    let (_, src_file) = db.add_file_at("p/Use.java", "package p; class Use {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    for enum_name in ["BodiedEnum", "AbstractBodiedEnum"] {
        let tid = library(db, enum_name);
        let decl = vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, tid);
        assert_eq!(decl.kind(db), DeclKind::Enum, "{enum_name}");
        assert!(
            !decl.modifiers(db).contains(Modifiers::FINAL),
            "{enum_name} should lack ACC_FINAL"
        );
        assert!(
            !known_subtypes(db, tid).closed,
            "non-final bytecode enum must be open ({enum_name})"
        );
    }

    assert_eq!(
        vlie_declaration_index::type_decl_in(db, ClassViewKey::POOL, library(db, "Mark")).kind(db),
        DeclKind::AnnotationDecl
    );

    for (name, expected_closed) in [
        ("OpenClass", false),
        ("FinalClass", true),
        ("AbstractClass", false),
        ("Iface", false),
        ("SealedIface", true),
        ("SealedImpl", true),
        ("Mark", false),
        ("PointRecord", true),
        ("PlainEnum", true),
        ("MissingBytecode", false),
    ] {
        assert_eq!(
            known_subtypes(db, library(db, name)).closed,
            expected_closed,
            "library {name}"
        );
    }

    // Error origin, unregistered source file, and missing class in an existing file -> open.
    let err = known_subtypes(
        db,
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &["Err"])),
    );
    assert!(!err.closed && err.workspace.is_empty() && err.classpath.is_empty());
    assert!(!known_subtypes(db, source(db, FileId::new(999), "Ghost")).closed);
    assert!(!known_subtypes(db, source(db, src_file, "DoesNotExist")).closed);
}

#[test]
fn library_classpath_subtypes_walk_transitive_supertypes_and_deduplicate() {
    let mut db = with_library(&[
        (
            "lib/Root",
            class_file("lib/Root", "java/lang/Object", PUBLIC, &[]),
        ),
        ("lib/Mid", class_file("lib/Mid", "lib/Root", PUBLIC, &[])),
        ("lib/Leaf", class_file("lib/Leaf", "lib/Mid", FINAL, &[])),
        (
            "lib/SealedBase",
            class_file(
                "lib/SealedBase",
                "java/lang/Object",
                PUBLIC,
                &["lib/Permitted"],
            ),
        ),
        (
            "lib/Permitted",
            class_file("lib/Permitted", "lib/SealedBase", FINAL, &[]),
        ),
        (
            "lib/Iface",
            class_file("lib/Iface", "java/lang/Object", INTERFACE, &[]),
        ),
        (
            "lib/DupImpl",
            class_file_with_interfaces(
                "lib/DupImpl",
                "java/lang/Object",
                &["lib/Iface", "lib/Iface"],
                FINAL,
                &[],
            ),
        ),
    ]);
    db.add_file_at(
        "p/User.java",
        "package p;\nimport lib.Leaf;\nimport lib.Permitted;\nimport lib.DupImpl;\nclass User {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let db = db.db();

    assert_eq!(
        names(db, &known_subtypes(db, library(db, "Root")).classpath),
        ["Mid"]
    );
    assert_eq!(
        names(db, &known_subtypes(db, library(db, "Mid")).classpath),
        ["Leaf"]
    );
    assert_eq!(
        names(db, &known_subtypes(db, library(db, "SealedBase")).classpath),
        ["Permitted"]
    );
    assert_eq!(
        names(db, &known_subtypes(db, library(db, "Iface")).classpath),
        ["DupImpl"]
    );
}
