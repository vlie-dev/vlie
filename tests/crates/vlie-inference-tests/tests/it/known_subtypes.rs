// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_salsa::{FqName, Language};
use vlie_test_mocks::TestDb;

use std::sync::Arc;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::Modifiers;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_hierarchy::{direct_supertypes, known_subtypes, kotlin_sealed_subtypes};

fn source<'db>(db: &'db dyn Db, file: FileId, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments("p", &[name]),
    )
}

fn names<'db>(db: &'db dyn Db, types: &[TypeId<'db>]) -> Vec<String> {
    let mut names: Vec<String> = types
        .iter()
        .map(|tid| tid.fqn(db).class_path.join("."))
        .collect();
    names.sort_unstable();
    names
}

/// The closed flag of each type `text` declares, by name.
fn closed_flags(language: Language, text: &str, expected: &[(&str, bool)]) {
    let mut db = TestDb::new();
    let path = if language.is_kotlin() {
        "p/A.kt"
    } else {
        "p/A.java"
    };
    let (_, file) = db.add_file_at(path, text, language);
    db.seal_workspace();
    for &(name, closed) in expected {
        let found = known_subtypes(db.db(), source(db.db(), file, name));
        assert_eq!(found.closed, closed, "{language:?} {name}");
    }
}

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
    let hidden = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("p", &["A", "Hidden"]),
    );
    let found = known_subtypes(db.db(), hidden);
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
        let base = source(db.db(), file, "Base");
        let found = known_subtypes(db.db(), base);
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

/// A class file `name` extending `superclass`, both internal names, at
/// version 61, with `access` flags, no members, and a `PermittedSubclasses`
/// attribute when `permitted` lists any.
fn class_file(name: &str, superclass: &str, access: u16, permitted: &[&str]) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let class = |name_at: u16| {
        let mut e = vec![7];
        e.extend(name_at.to_be_bytes());
        e
    };
    let mut pool = vec![utf8(name), class(1), utf8(superclass), class(3)];
    pool.push(utf8("PermittedSubclasses"));
    let mut subclasses = Vec::new();
    for sub in permitted {
        let at = pool.len() as u16 + 1;
        pool.push(utf8(sub));
        pool.push(class(at));
        subclasses.push(at + 1);
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    out.extend(pool.concat());
    out.extend(access.to_be_bytes());
    // This class, its superclass, and no interfaces, fields or methods.
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 0]);
    out.extend(u16::from(!permitted.is_empty()).to_be_bytes());
    if !permitted.is_empty() {
        out.extend(5u16.to_be_bytes());
        out.extend((2 + 2 * subclasses.len() as u32).to_be_bytes());
        out.extend((subclasses.len() as u16).to_be_bytes());
        out.extend(subclasses.iter().flat_map(|at| at.to_be_bytes()));
    }
    out
}

const PUBLIC: u16 = 0x0021;
const FINAL: u16 = 0x0031;

/// A database whose classpath is one directory holding `classes`, which the
/// returned guard removes.
fn with_library(classes: &[(&str, Vec<u8>)]) -> (TestDb, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    for (name, bytes) in classes {
        std::fs::write(dir.path().join(format!("{name}.class")), bytes).unwrap();
    }
    // The stub cache is keyed by this hash, so it follows the content.
    let mut hash = [0u8; 16];
    for (at, byte) in classes.iter().flat_map(|(_, bytes)| bytes).enumerate() {
        hash[at % 16] = hash[at % 16].wrapping_mul(31).wrapping_add(*byte);
    }
    let mut db = TestDb::new();
    let jars = Arc::from(vec![vlie_salsa::JarEntry::new(
        dir.path().to_path_buf(),
        hash,
    )]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    (db, dir)
}

fn library<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("lib", &[name]),
    )
}

#[test]
fn a_library_subtype_comes_from_its_stub() {
    let (mut db, _dir) = with_library(&[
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
    let (mut db, _dir) = with_library(&[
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
/// `PermittedSubclasses`, so what extends it isn't listed.
#[test]
fn a_sealed_library_class_without_a_permitted_list_is_open() {
    let jar = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", jar.is_some()) {
        return;
    }
    let Some(jar) = jar else { return };
    let mut db = TestDb::new();
    let jars = Arc::from(vec![vlie_salsa::JarEntry::new(jar, [0; 16])]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let scope = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["DeepRecursiveScope"]),
    );
    let decl = vlie_declaration_index::type_decl_in(db.db(), ClassViewKey::POOL, scope);
    assert_eq!(decl.kind(db.db()), DeclKind::Class);
    // The metadata records `sealed`; with no list, the class stays open.
    assert_eq!(
        decl.modifiers(db.db()),
        Modifiers::ABSTRACT | Modifiers::SEALED
    );
    assert!(decl.permitted_subtypes(db.db()).is_none());
    assert!(!known_subtypes(db.db(), scope).closed);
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
        let hidden = TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("p", &["A", "Hidden"]),
        );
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
fn kotlin_sealed_subtypes_reads_implied_permits_of_java_16_sealed_type() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = TestDb::new();
    let (_, java_file) = db.add_file_at(
        "p/Shape.java",
        "package p;\n\
         public sealed interface Shape permits Circle {}\n\
         final class Circle implements Shape {}\n\
         final class Square implements Shape {}\n",
        Language::Java,
    );
    let (_, kotlin_file) = db.add_file_at(
        "p/Use.kt",
        "package p\nfun check(s: Shape) = when (s) { is Circle -> 1; else -> 2 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();

    // Release 16 on JDK 25: Kotlin consumer sees the implied compilation-unit
    // subtypes `[Circle, Square]`, not the unread `permits Circle`.
    let lv_16_on_25 = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V25,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_16_on_25);
    let shape = source(db.db(), java_file, "Shape");
    let found = kotlin_sealed_subtypes(db.db(), kotlin_file, shape).expect("sealed");
    assert!(found.complete);
    assert_eq!(names(db.db(), &found.types), ["Circle", "Square"]);

    // Compiler's own preview release (JDK 16): written `permits Circle` holds.
    let lv_16_on_16 = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion::V16,
            java_compiler: JavaVersion::V16,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(lv_16_on_16);
    let shape = source(db.db(), java_file, "Shape");
    let found = kotlin_sealed_subtypes(db.db(), kotlin_file, shape).expect("sealed");
    assert!(found.complete);
    assert_eq!(names(db.db(), &found.types), ["Circle"]);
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
        "package p;\n\
         interface Dup {}\n\
         class Impl implements Dup, Dup {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let found = known_subtypes(db.db(), source(db.db(), file, "Dup"));
    assert_eq!(names(db.db(), &found.workspace), ["Impl"]);
}
