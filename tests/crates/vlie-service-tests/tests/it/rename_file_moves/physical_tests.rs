// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::{TestDb, applied, moved_texts};
use super::*;

/// Distinct source views contribute imports to one shared package edit,
/// including when a package and an import have the same insertion anchor.
#[test]
fn file_moves_union_compilation_imports() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    for (language, refining) in [
        (Language::Java, false),
        (Language::Kotlin, false),
        (Language::Kotlin, true),
    ] {
        let mut db = TestDb::new();
        let (
            path,
            text,
            one_path,
            one_text,
            two_path,
            two_text,
            user_path,
            user_text,
            old_package,
        ) = if language == Language::Java {
            (
                "shared/p/Shared.java",
                "package p;\npublic class Shared { One a; Two b; }\n",
                "one/p/One.java",
                "package p; public class One {}",
                "two/p/Two.java",
                "package p; public class Two {}",
                "two/p/User.java",
                "package p; class User { Shared s; }",
                "p.",
            )
        } else {
            (
                "shared/Shared.kt",
                "class Shared(val a: One, val b: Two)\n",
                "one/One.kt",
                "class One",
                "two/Two.kt",
                "class Two",
                "two/User.kt",
                "class User(val s: Shared)",
                "",
            )
        };
        let (primary, primary_id) = db.add_file_at(path, text, language);
        let (_, secondary_id) = db.add_file_at(path, text, language);
        let (_, one_id) = db.add_file_at(one_path, one_text, language);
        let (_, two_id) = db.add_file_at(two_path, two_text, language);
        let (user, user_id) = db.add_file_at(user_path, user_text, language);
        db.seal_workspace();
        let one = CompilationId {
            module: "app".into(),
            name: "one".into(),
        };
        let two = CompilationId {
            module: "app".into(),
            name: "two".into(),
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (primary_id, one.clone()),
                (one_id, one.clone()),
                (secondary_id, two.clone()),
                (two_id, if refining { one.clone() } else { two.clone() }),
                (user_id, two.clone()),
            ]),
            BTreeMap::from([
                (one.clone(), Compilation::default()),
                (
                    two,
                    Compilation {
                        kmp_depends_on: if refining { vec![one] } else { Vec::new() },
                        ..Compilation::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(table);

        let moved = moved_files(
            db.db(),
            &[FileMove {
                file: primary,
                package: PackageName::for_source(db.db(), primary, "q"),
                stem: None,
            }],
            &|_| ImportLayout::default(),
        )
        .unwrap();
        let texts = applied(&db, &moved, &[primary, user]);
        assert!(texts[0].contains("package q"), "{texts:?}");
        for name in ["One", "Two"] {
            assert!(
                texts[0].contains(&format!("import {old_package}{name}")),
                "{texts:?}"
            );
        }
        assert!(texts[1].contains("import q.Shared"), "{texts:?}");
        assert_eq!(
            moved
                .file_edits
                .iter()
                .filter(|edit| edit.file == primary_id)
                .count(),
            1
        );
        assert!(
            !moved
                .file_edits
                .iter()
                .any(|edit| edit.file == secondary_id)
        );
    }
}

/// An import added by a Java 8 view must also be spellable in a
/// modern view of the same physical consumer.
#[test]
fn file_moves_refuse_imports_invalid_in_another_view() {
    use std::collections::BTreeMap;
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = TestDb::new();
    let (source, _) =
        db.add_file_at("p/A.java", "package p; public class A {}", Language::Java);
    let (_, primary) =
        db.add_file_at("p/U.java", "package p; class U { A a; }", Language::Java);
    let (_, secondary) =
        db.add_file_at("p/U.java", "package p; class U { A a; }", Language::Java);
    let levels = LanguageVersions::new(
        db.db(),
        BTreeMap::from([
            (
                primary,
                TargetVersions {
                    java: JavaVersion::MIN,
                    ..TargetVersions::default()
                },
            ),
            (
                secondary,
                TargetVersions {
                    java: JavaVersion::LATEST,
                    ..TargetVersions::default()
                },
            ),
        ]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(levels);
    db.seal_workspace();
    let package = PackageName::parse("_", Language::Java, JavaVersion::MIN).unwrap();
    let result = moved_files(
        db.db(),
        &[FileMove {
            file: source,
            package: Some(package),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    );
    assert!(matches!(result, Err(RenameError::InvalidName(name)) if name.as_str() == "_"));
}

/// REQ-9866: Java and Kotlin consumers use their own spelling of a moved
/// Kotlin type's package.
#[test]
fn moved_package_spelling_follows_the_consumer_language() {
    let texts = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\nclass A\n"),
            (
                "src/q/U.java",
                "package q;\nimport p.A;\nclass U { A a; }\n",
            ),
            ("src/q/V.kt", "package q\nimport p.A\nclass V(val a: A)\n"),
        ],
        &[(0, Some("when"), None)],
    );
    assert!(texts[0].contains("package `when`"));
    assert!(texts[1].contains("import when.A;"));
    assert!(texts[2].contains("import `when`.A"));
}

/// A destination can admit a package name that the original compilation
/// would reject. The checked package retains the destination's level.
#[test]
fn moved_package_spelling_follows_the_consumer_language_level() {
    let mut db = TestDb::new();
    let (source, _) = db.add_file_at("src/p/A.java", "package p; class A {}", Language::Java);
    db.seal_workspace();
    let package = PackageName::parse("_", Language::Java, vlie_core::JavaVersion::MIN).unwrap();
    let moved = moved_files(
        db.db(),
        &[FileMove {
            file: source,
            package: Some(package),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(applied(&db, &moved, &[source]), ["package _; class A {}"]);
}
