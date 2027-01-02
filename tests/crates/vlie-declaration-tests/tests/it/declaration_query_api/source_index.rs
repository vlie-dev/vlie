// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Names looked up in source and on the classpath, as one file, one view or
//! the whole workspace sees them.

use std::collections::BTreeMap;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_declaration_index::{
    ClassViewKey, ScopedTypeIndex, classpath_type_id, classpath_type_id_from, is_importable_from,
    is_importable_from_in, package_declares_types, package_exists, resolve_type_id,
    resolve_type_id_from, resolve_type_id_in_view,
};
use vlie_salsa::{Compilation, JarEntry, Language, LanguageVersions, TestDb, TypeId};

use super::{
    Archives, ClassFile, PUBLIC, compile, depending, id, library_class, reading, set_classpath,
    shown, source_class,
};

/// Source comes before the classpath, each file before a dependency, and a
/// class neither holds is found nowhere.
#[test]
fn a_name_is_found_in_source_first() {
    let mut archives = Archives::new();
    let library = archives.add(
        "library.jar",
        &[
            ClassFile::new("p/Shared"),
            ClassFile::new("p/Library"),
            ClassFile::new("Bare"),
        ],
    );
    let hidden = archives.add("hidden.jar", &[ClassFile::new("p/Hidden")]);
    let mut fixture = TestDb::new();
    let (_, main) = fixture.add_java("package p; class Shared {} class Main {}");
    let (_, test) = fixture.add_java("package p; class Shared {} class Test {}");
    let (_, loose) = fixture.add_java("class Loose {}");
    fixture.seal_workspace();
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(main, "main"), (test, "test")],
        [
            ("main", reading(&[&library])),
            (
                "test",
                Compilation {
                    archives: reading(&[&library]).archives,
                    ..depending(&["main"])
                },
            ),
        ],
    );
    let db = fixture.db();
    let show = |found: Option<TypeId<'_>>| found.map(|tid| shown(db, tid));
    for (package, name, pool, from_main, from_test) in [
        (
            "p",
            "Shared",
            Some("0:p.Shared"),
            Some("0:p.Shared"),
            Some("1:p.Shared"),
        ),
        (
            "p",
            "Main",
            Some("0:p.Main"),
            Some("0:p.Main"),
            Some("0:p.Main"),
        ),
        ("p", "Test", Some("1:p.Test"), None, Some("1:p.Test")),
        (
            "p",
            "Library",
            Some("lib:p.Library"),
            Some("lib:p.Library"),
            Some("lib:p.Library"),
        ),
        ("p", "Hidden", Some("lib:p.Hidden"), None, None),
        (
            "",
            "Bare",
            Some("lib:Bare"),
            Some("lib:Bare"),
            Some("lib:Bare"),
        ),
        // A file of no compilation is visible to all of them.
        (
            "",
            "Loose",
            Some("2:Loose"),
            Some("2:Loose"),
            Some("2:Loose"),
        ),
        ("p", "Gone", None, None, None),
        ("q", "Shared", None, None, None),
    ] {
        assert_eq!(
            show(resolve_type_id(db, package, name)).as_deref(),
            pool,
            "{name}"
        );
        for (from, expected) in [(main, from_main), (test, from_test), (loose, pool)] {
            let view = ClassViewKey::of_file(db, from);
            let by_file = resolve_type_id_from(db, from, package, name);
            assert_eq!(show(by_file).as_deref(), expected, "{name} from {from:?}");
            let by_view = resolve_type_id_in_view(db, view, package, name);
            assert_eq!(by_view, by_file, "{name} from {from:?}");
        }
        // A preferred archive hides neither source nor another archive.
        let view = ClassViewKey::of_archive(db, 0).unwrap();
        let found = resolve_type_id_in_view(db, view, package, name);
        assert_eq!(show(found).as_deref(), pool, "{name}");
    }
    assert!(classpath_type_id(db, "p", "Main").is_none());
    assert!(classpath_type_id_from(db, main, "p", "Hidden").is_none());
    assert!(hidden.exists());
}

/// A package lists each top-level type once, as a lookup by its name gives
/// it. Member classes and the two descriptor files are no such types.
#[test]
fn a_package_lists_what_a_lookup_finds() {
    let mut archives = Archives::new();
    let library = archives.add(
        "library.jar",
        &[
            ClassFile::new("p/Both"),
            ClassFile::new("p/Library"),
            ClassFile::new("p/Library$Member"),
            ClassFile::new("p/package-info"),
            ClassFile::new("p/module-info"),
            ClassFile::new("p/deep/Deeper"),
        ],
    );
    archives.add("hidden.jar", &[ClassFile::new("p/Hidden")]);
    let mut fixture = TestDb::new();
    let (_, main) = fixture.add_java("package p; class Both { class Member {} } class Source {}");
    let (_, test) = fixture.add_java("package p; class OnlyTest {}");
    fixture.seal_workspace();
    let list = |fixture: &TestDb, file| {
        let db = fixture.db();
        let scoped = ScopedTypeIndex::new(db, file);
        assert_eq!(scoped.from(), file);
        scoped
            .types_in_package("p")
            .into_iter()
            .map(|(name, tid)| {
                assert_eq!(resolve_type_id_from(db, file, "p", &name), Some(tid));
                shown(db, tid)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        list(&fixture, main),
        ["0:p.Both", "1:p.OnlyTest", "0:p.Source"]
    );
    archives.install(&mut fixture);
    compile(
        &mut fixture,
        &[(main, "main"), (test, "test")],
        [("main", reading(&[&library])), ("test", reading(&[]))],
    );
    assert_eq!(
        list(&fixture, main),
        ["0:p.Both", "lib:p.Library", "0:p.Source"]
    );
    assert_eq!(list(&fixture, test), ["1:p.OnlyTest"]);
    let scoped = ScopedTypeIndex::new(fixture.db(), main);
    assert!(scoped.types_in_package("q").is_empty());
    assert!(scoped.lookup("p", "Library").is_empty(), "source alone");
}

/// An import brings in an accessible type alone (JLS 6.6.1, 7.5.2). A
/// protected member is accessible in a class body and no import is in one.
#[test]
fn an_import_reaches_accessible_types() {
    let members = [
        ("p/L$Open", "p/L", "Open", 0x0009),
        ("p/L$Guarded", "p/L", "Guarded", 0x000c),
        ("p/L$Own", "p/L", "Own", 0x0008),
        ("p/L$Secret", "p/L", "Secret", 0x000a),
    ];
    let member = |name, flags| ClassFile {
        inner: &members,
        flags,
        ..ClassFile::new(name)
    };
    let mut archives = Archives::new();
    archives.add(
        "library.jar",
        &[
            ClassFile {
                inner: &members,
                ..ClassFile::new("p/L")
            },
            member("p/L$Open", PUBLIC),
            member("p/L$Guarded", PUBLIC),
            member("p/L$Own", 0x0020),
            member("p/L$Secret", 0x0020),
            ClassFile {
                flags: 0x0020,
                ..ClassFile::new("p/PackageOnly")
            },
        ],
    );
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java(
        "package p; public class J { public static class Open {} protected static class Guarded {} \
         static class Own {} private static class Secret {} } class PackageOnly {}",
    );
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    for (member, anywhere, own_package) in [
        ("Open", true, true),
        ("Guarded", false, true),
        ("Own", false, true),
        ("Secret", false, false),
    ] {
        for tid in [
            source_class(db, file, "p", &["J", member]),
            library_class(db, "p", &["L", member]),
        ] {
            let name = shown(db, tid);
            assert_eq!(is_importable_from(db, tid, "q"), anywhere, "{name}");
            assert_eq!(is_importable_from(db, tid, "p.sub"), anywhere, "{name}");
            assert_eq!(is_importable_from(db, tid, "p"), own_package, "{name}");
        }
    }
    for tid in [
        source_class(db, file, "p", &["PackageOnly"]),
        library_class(db, "p", &["PackageOnly"]),
    ] {
        assert!(!is_importable_from(db, tid, "q"));
        assert!(is_importable_from(db, tid, "p"));
    }
}

/// A Kotlin `internal` class is open to its own module and to the
/// compilations that name it a friend.
#[test]
fn an_import_reaches_internal_types_of_friends() {
    let mut fixture = TestDb::new();
    let (_, main) = fixture.add_kotlin("package p\ninternal class Hidden");
    let (_, loose) = fixture.add_kotlin("package p\ninternal class Loose");
    fixture.seal_workspace();
    compile(
        &mut fixture,
        &[(main, "main")],
        [
            ("main", Compilation::default()),
            (
                "test",
                Compilation {
                    friend_compilations: vec![id("main")],
                    ..depending(&["main"])
                },
            ),
            ("other", depending(&["main"])),
        ],
    );
    let db = fixture.db();
    let hidden = source_class(db, main, "p", &["Hidden"]);
    for (from, expected) in [("main", true), ("test", true), ("other", false)] {
        let view = ClassViewKey::of_kotlin_compilation(db, id(from));
        assert_eq!(
            is_importable_from_in(db, view, hidden, "q"),
            expected,
            "{from}"
        );
        // Nothing says what a file of no compilation belongs to.
        let loose = source_class(db, loose, "p", &["Loose"]);
        assert!(is_importable_from_in(db, view, loose, "q"));
    }
    assert!(
        is_importable_from(db, hidden, "q"),
        "a reader of no compilation"
    );
}

/// `javac --release N` reads the JDK of release N, which `ct.sym` records.
/// A class a later release added isn't there.
#[test]
fn a_release_has_the_jdk_classes_of_its_time() {
    let mut archives = Archives::new();
    archives.platform(
        "image.jar",
        &[
            ClassFile::new("java/util/Old"),
            ClassFile::new("java/util/New"),
            ClassFile::new("BareNew"),
        ],
    );
    archives.add("library.jar", &[ClassFile::new("java/util/Library")]);
    let old = ClassFile::new("java/util/Old").bytes();
    let new = ClassFile::new("java/util/New").bytes();
    archives.add_raw(
        "ct.sym",
        &[
            ("89/java.base/java/util/Old.sig".into(), old),
            ("9/java.base/java/util/New.sig".into(), new),
        ],
    );
    let ct_sym = archives.entries.pop().unwrap();
    let image = archives.entries.clone();
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("class Use {}");
    fixture.seal_workspace();
    let mut found = |entries: &[JarEntry], java, java_release, package: &str, name: &str| {
        set_classpath(&mut fixture, entries);
        let versions = TargetVersions {
            java: JavaVersion(java),
            java_release,
            ..TargetVersions::default()
        };
        let input = LanguageVersions::new(fixture.db(), BTreeMap::new(), versions);
        fixture.db_mut().set_language_versions(input);
        classpath_type_id_from(fixture.db(), file, package, name).is_some()
    };
    let beside = [image.clone(), vec![ct_sym]].concat();
    // A `ct.sym` outside the classpath is found beside the image.
    for entries in [&image, &beside] {
        for (java, release, name, expected) in [
            (8, true, "Old", true),
            (8, true, "New", false),
            (9, true, "New", true),
            // A source level alone keeps the whole image.
            (8, false, "New", true),
            // `ct.sym` says nothing about release 10, so nothing is dropped.
            (10, true, "New", true),
            (JavaVersion::LATEST.0, true, "New", true),
            (8, true, "Library", true),
            (8, true, "Gone", false),
        ] {
            assert_eq!(
                found(entries, java, release, "java.util", name),
                expected,
                "{name} at {java}, --release {release}"
            );
        }
        assert!(!found(entries, 8, true, "", "BareNew"));
        assert!(found(entries, 8, false, "", "BareNew"));
    }
}

/// A package exists through a type in it or below it. Only a type directly
/// in it makes it one that holds types.
#[test]
fn a_package_exists_through_its_types() {
    let mut archives = Archives::new();
    archives.add(
        "library.jar",
        &[ClassFile::new("lib/deep/L"), ClassFile::new("lib/deep/M$N")],
    );
    let mut fixture = TestDb::new();
    fixture.add_java("package src.deep; class J {}");
    fixture.add_kotlin("package top.deep\nfun only() {}");
    fixture.add_kotlin("package alias\ntypealias Only = Int");
    fixture.seal_workspace();
    let db = fixture.db();
    assert!(!package_exists(db, Language::Java, "lib.deep"));
    assert!(!package_declares_types(db, "lib.deep"));
    archives.install(&mut fixture);
    let db = fixture.db();
    for (package, java, kotlin, declares) in [
        ("", true, true, false),
        ("src", true, true, false),
        ("src.deep", true, true, true),
        ("src.dee", false, false, false),
        ("src.deep.er", false, false, false),
        ("lib", true, true, false),
        ("lib.deep", true, true, true),
        ("lib.d", false, false, false),
        // The functions compile into a class that Java sees.
        ("top.deep", true, true, true),
        // An alias compiles into nothing, so only Kotlin names its package.
        ("alias", false, true, false),
        ("alias.more", false, false, false),
        ("gone", false, false, false),
    ] {
        assert_eq!(
            package_exists(db, Language::Java, package),
            java,
            "{package}"
        );
        assert_eq!(
            package_exists(db, Language::Kotlin, package),
            kotlin,
            "{package}"
        );
        assert_eq!(package_declares_types(db, package), declares, "{package}");
    }
}
