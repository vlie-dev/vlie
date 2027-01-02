// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for file-move bug fixes plus contract tests for
//! `file_moves.rs` and `file_moves/package_name.rs`.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language};
use vlie_ide_edit::{
    formatting::ImportLayout,
    transaction::{RefactoringTransaction, apply},
};
use vlie_ide_rename::{
    file_moves::{FileMove, PackageName, java_class_name, moved_files},
    rename::RenameError,
};
use vlie_salsa::{AvailabilityLevel, LanguageVersions, SourceFile, TestDb};

fn applied(db: &TestDb, tx: &RefactoringTransaction, files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let id = file.file_id(db.db());
            let text = file.content(db.db());
            match tx.file_edits.iter().find(|e| e.file == id) {
                Some(edit) => apply(text, &edit.edits),
                None => text.to_string(),
            }
        })
        .collect()
}

#[test]
fn moved_files_extracts_stem_with_windows_path_separators_in_java_and_kotlin() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            r"src\p\A.java",
            "package p;\n\npublic class A { B b; }\n",
            Language::Java,
        )
        .0;
    let b = db
        .add_file_at(
            r"src\p\B.java",
            "package p;\n\npublic class B { A a; }\n",
            Language::Java,
        )
        .0;
    let k = db
        .add_file_at(
            r"src\p\Box.kt",
            "package p\n\nclass Box\n",
            Language::Kotlin,
        )
        .0;
    let k_user = db
        .add_file_at(
            r"src\p\UseBox.kt",
            "package p\n\nfun make(): Box = Box()\n",
            Language::Kotlin,
        )
        .0;
    db.seal_workspace();

    let tx_java = moved_files(
        db.db(),
        &[FileMove {
            file: a,
            package: None,
            stem: Some(SmolStr::from("Alpha")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx_java, &[a, b]),
        [
            "package p;\n\npublic class Alpha { B b; }\n",
            "package p;\n\npublic class B { Alpha a; }\n",
        ]
    );

    let tx_kt = moved_files(
        db.db(),
        &[FileMove {
            file: k,
            package: None,
            stem: Some(SmolStr::from("Crate")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx_kt, &[k, k_user]),
        [
            "package p\n\nclass Crate\n",
            "package p\n\nfun make(): Crate = Crate()\n",
        ]
    );
}

#[test]
fn moved_files_windows_path_separators_work_with_simultaneous_package_and_stem_move() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            r"src\p\sub\A.java",
            "package p.sub;\n\npublic class A {}\n",
            Language::Java,
        )
        .0;
    let user = db
        .add_file_at(
            r"src\q\User.java",
            "package q;\n\nimport p.sub.A;\n\nclass User { A a; }\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let tx = moved_files(
        db.db(),
        &[FileMove {
            file: a,
            package: PackageName::for_source(db.db(), a, "r.next"),
            stem: Some(SmolStr::from("Alpha")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx, &[a, user]),
        [
            "package r.next;\n\npublic class Alpha {}\n",
            "package q;\n\nimport r.next.Alpha;\n\nclass User { Alpha a; }\n",
        ]
    );
}

#[test]
fn batch_move_imports_renamed_stayed_type_when_package_is_none() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            "src/p/A.java",
            "package p;\n\npublic class A { B b; }\n",
            Language::Java,
        )
        .0;
    let b = db
        .add_file_at(
            "src/p/B.java",
            "package p;\n\npublic class B {}\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let tx = moved_files(
        db.db(),
        &[
            FileMove {
                file: a,
                package: PackageName::for_source(db.db(), a, "q"),
                stem: None,
            },
            FileMove {
                file: b,
                package: None,
                stem: Some(SmolStr::from("B2")),
            },
        ],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx, &[a, b]),
        [
            "package q;\n\nimport p.B2;\n\npublic class A { B2 b; }\n",
            "package p;\n\npublic class B2 {}\n",
        ]
    );
}

#[test]
fn batch_move_imports_renamed_stayed_type_when_package_is_explicitly_unchanged() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            "src/p/A.java",
            "package p;\n\npublic class A { B b; }\n",
            Language::Java,
        )
        .0;
    let b = db
        .add_file_at(
            "src/p/B.java",
            "package p;\n\npublic class B {}\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let tx = moved_files(
        db.db(),
        &[
            FileMove {
                file: a,
                package: PackageName::for_source(db.db(), a, "q"),
                stem: None,
            },
            FileMove {
                file: b,
                package: PackageName::for_source(db.db(), b, "p"),
                stem: Some(SmolStr::from("B2")),
            },
        ],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx, &[a, b]),
        [
            "package q;\n\nimport p.B2;\n\npublic class A { B2 b; }\n",
            "package p;\n\npublic class B2 {}\n",
        ]
    );
}

#[test]
fn batch_move_in_kotlin_imports_renamed_stayed_class_and_facade() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            "src/p/A.java",
            "package p;\n\npublic class A { int f() { return HelpersKt.one(); } }\n",
            Language::Java,
        )
        .0;
    let helpers = db
        .add_file_at(
            "src/p/Helpers.kt",
            "package p\n\nfun one(): Int = 1\n",
            Language::Kotlin,
        )
        .0;
    db.seal_workspace();

    let tx = moved_files(
        db.db(),
        &[
            FileMove {
                file: a,
                package: PackageName::for_source(db.db(), a, "q"),
                stem: None,
            },
            FileMove {
                file: helpers,
                package: None,
                stem: Some(SmolStr::from("Tools")),
            },
        ],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &tx, &[a, helpers]),
        [
            "package q;\n\nimport p.ToolsKt;\n\npublic class A { int f() { return ToolsKt.one(); } }\n",
            "package p\n\nfun one(): Int = 1\n",
        ]
    );
}

#[test]
fn moved_files_refuses_below_full_semantic_availability() {
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
    ] {
        let mut db = TestDb::at_availability(level);
        let a = db
            .add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java)
            .0;
        db.seal_workspace();
        let pkg = PackageName::parse("q", Language::Java, JavaVersion::LATEST);

        let err = moved_files(
            db.db(),
            &[FileMove {
                file: a,
                package: pkg,
                stem: None,
            }],
            &|_| ImportLayout::default(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            RenameError::NotRenamable {
                reason: "before the workspace is analyzed",
            }
        );
    }
}

#[test]
fn moved_files_rejects_package_name_with_mismatched_language() {
    let mut db = TestDb::new();
    let java_file = db
        .add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java)
        .0;
    let kt_file = db
        .add_file_at("src/p/B.kt", "package p\nclass B\n", Language::Kotlin)
        .0;
    db.seal_workspace();

    let kotlin_pkg = PackageName::parse("q", Language::Kotlin, JavaVersion::LATEST).unwrap();
    let java_err = moved_files(
        db.db(),
        &[FileMove {
            file: java_file,
            package: Some(kotlin_pkg),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap_err();
    assert_eq!(java_err, RenameError::InvalidName(SmolStr::from("q")));

    let java_pkg = PackageName::parse("q", Language::Java, JavaVersion::LATEST).unwrap();
    let kt_err = moved_files(
        db.db(),
        &[FileMove {
            file: kt_file,
            package: Some(java_pkg),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap_err();
    assert_eq!(kt_err, RenameError::InvalidName(SmolStr::from("q")));
}

#[test]
fn moved_files_rejects_restricted_java_class_names_per_release() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_file_at(
        "src/p/A.java",
        "package p;\npublic class A {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let levels = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            a_id,
            vlie_core::TargetVersions {
                java: JavaVersion::V21,
                ..vlie_core::TargetVersions::default()
            },
        )]),
        vlie_core::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(levels);

    for bad in ["record", "_", "var", "yield", "sealed", "permits"] {
        let err = moved_files(
            db.db(),
            &[FileMove {
                file: a,
                package: None,
                stem: Some(SmolStr::from(bad)),
            }],
            &|_| ImportLayout::default(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            RenameError::InvalidName(SmolStr::from(bad)),
            "Java 21 must reject stem `{bad}`"
        );
    }

    assert!(java_class_name("record", JavaVersion::MIN));
    assert!(!java_class_name("record", JavaVersion::V21));
    assert!(java_class_name("_", JavaVersion::MIN));
    assert!(!java_class_name("_", JavaVersion(9)));
    assert!(java_class_name("ValidClass", JavaVersion::V21));
}

#[test]
fn moved_files_kotlin_facade_only_stem_rename_updates_java_uses_and_respects_jvm_name() {
    let mut db = TestDb::new();
    let util = db
        .add_file_at(
            "src/p/OldUtil.kt",
            "package p\n\nfun ping(): Int = 1\n",
            Language::Kotlin,
        )
        .0;
    let pinned = db
        .add_file_at(
            "src/p/Pinned.kt",
            "@file:JvmName(\"CustomFacade\")\npackage p\n\nfun pong(): Int = 2\n",
            Language::Kotlin,
        )
        .0;
    let java_user = db
        .add_file_at(
            "src/q/User.java",
            "package q;\n\nimport p.OldUtilKt;\nimport p.CustomFacade;\n\nclass User {\n    int f() { return OldUtilKt.ping() + CustomFacade.pong(); }\n}\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let tx_util = moved_files(
        db.db(),
        &[FileMove {
            file: util,
            package: None,
            stem: Some(SmolStr::from("NewUtil")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    let out_user = applied(&db, &tx_util, &[java_user])[0].clone();
    assert!(out_user.contains("import p.NewUtilKt;"));
    assert!(out_user.contains("NewUtilKt.ping()"));

    // `@file:JvmName("CustomFacade")` pins the facade name, so stem rename leaves Java untouched.
    let tx_pinned = moved_files(
        db.db(),
        &[FileMove {
            file: pinned,
            package: None,
            stem: Some(SmolStr::from("RenamedPinned")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert!(tx_pinned.file_edits.is_empty());
}

#[test]
fn moved_files_java_stem_rename_without_matching_type_is_a_no_op() {
    let mut db = TestDb::new();
    let file = db
        .add_file_at(
            "src/p/Helpers.java",
            "package p;\n\nclass SomethingElse {}\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let tx = moved_files(
        db.db(),
        &[FileMove {
            file,
            package: None,
            stem: Some(SmolStr::from("Tools")),
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert!(tx.file_edits.is_empty());
}

#[test]
fn package_name_parse_from_segments_merge_and_accessors_enforce_invariants() {
    // Empty default package.
    let empty_java = PackageName::parse("", Language::Java, JavaVersion::LATEST).unwrap();
    assert_eq!(empty_java.raw(), "");
    assert_eq!(empty_java.spelling(), "");
    let empty_from_seg =
        PackageName::from_segments(&[], Language::Kotlin, JavaVersion::V21).unwrap();
    assert_eq!(empty_from_seg.raw(), "");
    assert_eq!(empty_from_seg.spelling(), "");

    // Empty segments and embedded dots are rejected.
    for bad in ["a..b", ".a", "a.", "."] {
        assert!(PackageName::parse(bad, Language::Java, JavaVersion::LATEST).is_none());
        assert!(PackageName::parse(bad, Language::Kotlin, JavaVersion::LATEST).is_none());
    }
    assert!(PackageName::from_segments(&[""], Language::Java, JavaVersion::LATEST).is_none());
    assert!(
        PackageName::from_segments(&["a", ""], Language::Kotlin, JavaVersion::LATEST).is_none()
    );
    assert!(PackageName::from_segments(&["a.b"], Language::Java, JavaVersion::LATEST).is_none());
    assert!(PackageName::from_segments(&["a.b"], Language::Kotlin, JavaVersion::LATEST).is_none());

    // `merge` with mismatched raw or language returns false without mutating `self`.
    let mut left = PackageName::parse("com.acme", Language::Java, JavaVersion::MIN).unwrap();
    let snapshot = left.clone();
    let diff_raw = PackageName::parse("com.other", Language::Java, JavaVersion::V21).unwrap();
    let diff_lang = PackageName::parse("com.acme", Language::Kotlin, JavaVersion::V21).unwrap();
    assert!(!left.merge(&diff_raw));
    assert_eq!(left, snapshot);
    assert!(!left.merge(&diff_lang));
    assert_eq!(left, snapshot);

    // `merge` with identical package retains the strictest (max) Java release.
    let higher = PackageName::parse("com.acme", Language::Java, JavaVersion::V21).unwrap();
    assert!(left.merge(&higher));
    assert_eq!(left.raw(), "com.acme");
    assert_eq!(left.spelling(), "com.acme");
    assert_eq!(left, higher);

    // `for_source` validates against the file's compilation view.
    let mut db = TestDb::new();
    let (file, id) = db.add_file_at("src/p/A.java", "package p;\nclass A {}\n", Language::Java);
    db.seal_workspace();
    let levels = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            id,
            vlie_core::TargetVersions {
                java: JavaVersion::V21,
                ..vlie_core::TargetVersions::default()
            },
        )]),
        vlie_core::TargetVersions::default(),
    );
    db.db_mut().set_language_versions(levels);
    assert!(PackageName::for_source(db.db(), file, "_").is_none());
    let valid = PackageName::for_source(db.db(), file, "org.demo").unwrap();
    assert_eq!(valid.raw(), "org.demo");
    assert_eq!(valid.spelling(), "org.demo");
}
