// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The subtypes a sealed class or interface permits, from source and from a
//! class file, and whether all of them are known.

use std::collections::BTreeMap;

use vlie_core::{JavaVersion, TargetVersions};
use vlie_declaration_resolution::{permitted_subtypes, permitted_subtypes_with_completeness};
use vlie_salsa::{LanguageVersions, TestDb, TypeId};

use crate::import_map_api::{jar_with_classes, set_classpath};

fn show(db: &TestDb, types: Vec<TypeId<'_>>) -> Vec<String> {
    types
        .into_iter()
        .map(|class| class.fqn(db.db()).display())
        .collect()
}

/// What the class `name` of package `p` permits, read from the last of the
/// Java files `sources`.
fn permitted(sources: &[&str], name: &str) -> Option<(Vec<String>, bool)> {
    let mut db = TestDb::new();
    let mut reader = None;
    for source in sources {
        reader = Some(db.add_java(source).1);
    }
    db.seal_workspace();
    let class = vlie_declaration_index::resolve_type_id(db.db(), "p", name)
        .unwrap_or_else(|| panic!("no class p.{name}"));
    let class = match sources[0].split_once("/* of ") {
        Some((_, rest)) => {
            let nested = rest.split(' ').next().expect("a name follows");
            vlie_declaration_index::declared_nested_type_id(db.db(), class, nested)
                .unwrap_or_else(|| panic!("no class {nested}"))
        }
        None => class,
    };
    let from = reader.expect("a source");
    let found = permitted_subtypes_with_completeness(db.db(), class, from);
    assert_eq!(
        permitted_subtypes(db.db(), class, from),
        found.as_ref().map(|(types, _)| types.clone()),
        "the release reads sealed types"
    );
    found.map(|(types, complete)| (show(&db, types), complete))
}

/// A `permits` clause is read as written: in its order, through the file's
/// imports, and without the class itself (JLS 8.1.6).
#[test]
fn a_written_clause_permits_the_classes_it_names() {
    let others = "package q; public final class Far extends p.S {}";
    for (source, types, complete) in [
        (
            "package p; public sealed class S permits B, A {} \
             final class A extends S {} final class B extends S {} final class C extends S {}",
            vec!["p.B", "p.A"],
            true,
        ),
        (
            "package p; import q.Far; public sealed class S permits Far {}",
            vec!["q.Far"],
            true,
        ),
        (
            "package p; public sealed class S permits q.Far {}",
            vec!["q.Far"],
            true,
        ),
        (
            "package p; import q.*; public sealed class S permits Far {}",
            vec!["q.Far"],
            true,
        ),
        // A name that finds nothing leaves the list incomplete.
        (
            "package p; public sealed class S permits Far {}",
            vec![],
            false,
        ),
        (
            "package p; public sealed class S permits A, Gone {} final class A extends S {}",
            vec!["p.A"],
            false,
        ),
        // The class is none of its own subtypes.
        (
            "package p; public sealed class S permits S, A {} final class A extends S {}",
            vec!["p.A"],
            false,
        ),
        // A repeated name is one class.
        (
            "package p; public sealed class S permits A, p.A {} final class A extends S {}",
            vec!["p.A"],
            true,
        ),
        (
            "package p; public sealed interface S permits A, B {} \
             record A() implements S {} enum B implements S { X }",
            vec!["p.A", "p.B"],
            true,
        ),
    ] {
        assert_eq!(
            permitted(&[source, others], "S"),
            Some((types.into_iter().map(String::from).collect(), complete)),
            "{source}"
        );
    }
}

/// Without a clause, the direct subclasses of the compilation unit are
/// permitted, member classes included and local ones not (JLS 8.1.6).
#[test]
fn an_omitted_clause_permits_the_direct_subclasses_of_its_file() {
    let other = "package p; final class Elsewhere extends S {}";
    for (source, types) in [
        (
            "package p; public sealed class S {} final class A extends S {} \
             non-sealed class B extends S {} final class C extends B {} final class D {}",
            vec!["p.A", "p.B"],
        ),
        (
            "package p; public sealed interface S { record In() implements S {} } \
             final class Out implements S {} interface Wide extends S {}",
            vec!["p.S.In", "p.Out", "p.Wide"],
        ),
        (
            "package p; public sealed class S { void f() { final class Local extends S {} } } \
             final class A extends S {}",
            vec!["p.A"],
        ),
        ("package p; public sealed class S {}", vec![]),
        (
            "package p; public class S { /* of Deep */ sealed static class Deep {} \
             static final class DeepA extends Deep {} } final class A extends S {}",
            vec!["p.S.DeepA"],
        ),
    ] {
        assert_eq!(
            permitted(&[source, other], "S"),
            Some((types.into_iter().map(String::from).collect(), true)),
            "{source}"
        );
    }
}

/// An enum is sealed when a constant of it has a body (JLS 8.9), and its
/// constants' classes have no name to list.
#[test]
fn an_enum_is_sealed_only_by_a_constant_with_a_body() {
    for (source, expected) in [
        (
            "package p; public enum S { A, B { } }",
            Some((vec![], true)),
        ),
        ("package p; public enum S { A, B }", None),
        ("package p; public enum S { A(1); S(int a) { } }", None),
    ] {
        assert_eq!(permitted(&[source], "S"), expected, "{source}");
    }
}

#[test]
fn a_class_that_is_not_sealed_permits_no_list() {
    for source in [
        "package p; public class S {} class A extends S {}",
        "package p; public final class S {}",
        "package p; public interface S {}",
        "package p; public non-sealed class S extends Top {} sealed class Top permits S {}",
        "package p; public record S() {}",
    ] {
        assert_eq!(permitted(&[source], "S"), None, "{source}");
    }
}

/// A Kotlin sealed class permits subclasses in any file of its package and
/// module, so no list of one file is its answer.
#[test]
fn a_kotlin_sealed_class_gives_no_list() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nsealed class S\nclass A : S()");
    let (_, reader) = db.add_java("package p; class Use {}");
    db.seal_workspace();
    let class = vlie_declaration_index::resolve_type_id(db.db(), "p", "S").unwrap();
    assert_eq!(permitted_subtypes(db.db(), class, reader), None);
    assert_eq!(
        permitted_subtypes_with_completeness(db.db(), class, reader),
        None
    );
}

/// Java 17 reads `sealed` and so does Java 15 or 16 as a preview of its own
/// compiler. Below that nothing is sealed for the reading file, whatever the
/// release of the file that declares the class.
#[test]
fn the_reading_files_release_decides_whether_a_class_is_sealed() {
    for (release, compiler, sealed) in [
        (JavaVersion::MIN, JavaVersion::V25, false),
        (JavaVersion(11), JavaVersion::V25, false),
        (JavaVersion::V16, JavaVersion::V25, false),
        (JavaVersion::V16, JavaVersion::V16, true),
        (JavaVersion::V17, JavaVersion::V25, true),
        (JavaVersion::V25, JavaVersion::V25, true),
    ] {
        let mut db = TestDb::new();
        db.add_java("package p; public sealed class S {} final class A extends S {}");
        let (_, reader) = db.add_java("package p; class Use {}");
        db.seal_workspace();
        let versions = TargetVersions {
            java: release,
            java_compiler: compiler,
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::from([(reader, versions)]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        let class = vlie_declaration_index::resolve_type_id(db.db(), "p", "S").unwrap();
        let types = permitted_subtypes(db.db(), class, reader).map(|types| show(&db, types));
        assert_eq!(
            types,
            sealed.then(|| vec!["p.A".to_owned()]),
            "--release {release:?} of {compiler:?}"
        );
        // Kotlin reads the class whatever the Java release.
        let (types, complete) =
            permitted_subtypes_with_completeness(db.db(), class, reader).expect("sealed");
        assert_eq!((show(&db, types), complete), (vec!["p.A".to_owned()], true));
    }
}

/// A Java 17 class file of `name` with a `PermittedSubclasses` attribute of
/// `permits`, or without one for `None` (JVMS 4.7.31).
fn class_file(name: &str, superclass: &str, permits: Option<&[&str]>) -> Vec<u8> {
    let mut pool: Vec<u8> = Vec::new();
    let mut count = 1u16;
    let mut utf8 = |text: &str| {
        pool.push(1);
        pool.extend((text.len() as u16).to_be_bytes());
        pool.extend(text.as_bytes());
        count += 1;
        count - 1
    };
    let names: Vec<u16> = [name, superclass, "PermittedSubclasses"]
        .iter()
        .chain(permits.unwrap_or_default())
        .map(|text| utf8(text))
        .collect();
    let first_class = count;
    for &name in names
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != 2)
        .map(|(_, name)| name)
    {
        pool.push(7);
        pool.extend(name.to_be_bytes());
        count += 1;
    }
    let mut bytes = 0xCAFE_BABE_u32.to_be_bytes().to_vec();
    bytes.extend([0, 0, 0, 61]);
    bytes.extend(count.to_be_bytes());
    bytes.extend(pool);
    for half in [0x0021, first_class, first_class + 1, 0, 0, 0] {
        bytes.extend(half.to_be_bytes());
    }
    bytes.extend(u16::from(permits.is_some()).to_be_bytes());
    if let Some(permits) = permits {
        let entries = permits.len() as u16;
        bytes.extend(names[2].to_be_bytes());
        bytes.extend((2 + 2 * u32::from(entries)).to_be_bytes());
        bytes.extend(entries.to_be_bytes());
        for at in 0..entries {
            bytes.extend((first_class + 2 + at).to_be_bytes());
        }
    }
    bytes
}

#[test]
fn a_class_file_permits_what_its_attribute_lists() {
    let object = "java/lang/Object";
    let (_dir, jar) = jar_with_classes(&[
        (
            "lib/S.class",
            class_file("lib/S", object, Some(&["lib/A", "lib/B"])),
        ),
        (
            "lib/Half.class",
            class_file("lib/Half", object, Some(&["lib/A", "lib/Gone"])),
        ),
        ("lib/Open.class", class_file("lib/Open", object, None)),
        ("lib/A.class", class_file("lib/A", "lib/S", None)),
        ("lib/B.class", class_file("lib/B", "lib/S", None)),
    ]);
    let mut db = TestDb::new();
    set_classpath(&mut db, &jar);
    let (_, reader) = db.add_java("package p; class Use {}");
    db.seal_workspace();
    for (name, expected) in [
        ("S", Some((vec!["lib.A", "lib.B"], true))),
        // A class that isn't on the classpath leaves the list incomplete.
        ("Half", Some((vec!["lib.A"], false))),
        ("Open", None),
        ("A", None),
    ] {
        let class = vlie_declaration_index::resolve_type_id(db.db(), "lib", name).unwrap();
        let found = permitted_subtypes_with_completeness(db.db(), class, reader);
        assert_eq!(
            permitted_subtypes(db.db(), class, reader),
            found.as_ref().map(|(types, _)| types.clone()),
            "{name}"
        );
        assert_eq!(
            found.map(|(types, complete)| (show(&db, types), complete)),
            expected.map(|(types, complete): (Vec<&str>, bool)| {
                (types.into_iter().map(String::from).collect(), complete)
            }),
            "{name}"
        );
    }
}
