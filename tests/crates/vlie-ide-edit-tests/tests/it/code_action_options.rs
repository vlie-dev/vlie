// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_ide_edit::code_action_api::options`.

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::code_action_api::{
    Answers, OptionKind, RefactoringOption, check_identifier, checked,
};
use vlie_ide_edit::transaction::TransactionError;
use vlie_salsa::{SourceFile, TestDb};

fn opt(key: &'static str, kind: OptionKind, default: Option<&'static str>) -> RefactoringOption {
    RefactoringOption {
        key: SmolStr::new_static(key),
        label: key.to_owned(),
        kind,
        default: default.map(SmolStr::new_static),
    }
}

fn answers_of(pairs: &[(&str, &str)]) -> Answers {
    pairs
        .iter()
        .map(|&(k, v)| (SmolStr::new(k), SmolStr::new(v)))
        .collect()
}

fn java_workspace() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_file_at(
        "DefaultPkg.java",
        "public class DefaultPkg {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Foo.java",
        "package p;\npublic class Foo {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Bar.java",
        "package p;\npublic class Bar {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Box.java",
        "package p;\npublic class Box<T> {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Ann.java",
        "package p;\npublic @interface Ann {}\n",
        Language::Java,
    );
    db.add_file_at(
        "p/Outer.java",
        "package p;\npublic class Outer<T> {\n    public class Inner<U> {}\n}\n",
        Language::Java,
    );
    db.add_file_at(
        "q/Sub.java",
        "package q;\npublic class Sub {}\n",
        Language::Java,
    );
    let (file, _) = db.add_file_at(
        "p/Host.java",
        "package p;\nimport q.Sub;\npublic class Host {}\n",
        Language::Java,
    );
    db.seal_workspace();
    (db, file)
}

fn kotlin_workspace() -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_file_at("RootKt.kt", "class RootKt\n", Language::Kotlin);
    db.add_file_at("k/Foo.kt", "package k\nclass Foo\n", Language::Kotlin);
    db.add_file_at("k/Bar.kt", "package k\nclass Bar\n", Language::Kotlin);
    db.add_file_at("k/Baz.kt", "package k\nclass Baz\n", Language::Kotlin);
    db.add_file_at(
        "k/Ann.kt",
        "package k\nannotation class Ann\n",
        Language::Kotlin,
    );
    db.add_file_at("m/Other.kt", "package m\nclass Other\n", Language::Kotlin);
    let (file, _) = db.add_file_at(
        "k/Host.kt",
        "package k\nimport m.Other\nclass Host\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    (db, file)
}

#[test]
fn check_identifier_validates_java_identifiers_and_rejects_keywords_and_malformed() {
    for valid in ["x", "fooBar", "_lead", "$dollar", "a1_2$", "Ω"] {
        assert_eq!(
            check_identifier("newName", valid, Language::Java),
            Ok(()),
            "expected valid Java identifier: {valid}"
        );
    }
    for invalid in [
        "", " ", "foo bar", "1abc", "a-b", "a.b", "_", "class", "return", "int", "true", "false",
        "null", "default", "static",
    ] {
        let err = check_identifier("newName", invalid, Language::Java)
            .expect_err(&format!("expected invalid Java identifier: {invalid:?}"));
        assert!(
            matches!(
                err,
                TransactionError::InvalidOption { ref key, ref reason }
                    if key == "newName" && reason.contains("not a valid identifier")
            ),
            "{invalid:?}: {err:?}"
        );
    }
}

#[test]
fn check_identifier_validates_kotlin_identifiers_backticks_and_keywords() {
    for valid in [
        "x",
        "camelCase",
        "_under",
        "a1",
        "with space",
        "class",
        "fun",
        "a-b",
    ] {
        assert_eq!(
            check_identifier("name", valid, Language::Kotlin),
            Ok(()),
            "expected valid Kotlin identifier (plain or backtick-quotable): {valid:?}"
        );
    }
    for invalid in [
        "",
        "`with space`",
        "`class`",
        "a.b",
        "a:b",
        "a;b",
        "a/b",
        "a\\b",
        "a[b]",
        "a<b>",
        "a\nb",
        "a\0b",
    ] {
        let err = check_identifier("name", invalid, Language::Kotlin)
            .expect_err(&format!("expected invalid Kotlin identifier: {invalid:?}"));
        assert!(
            matches!(
                err,
                TransactionError::InvalidOption { ref key, .. } if key == "name"
            ),
            "{invalid:?}: {err:?}"
        );
    }
}

#[test]
fn checked_rejects_unknown_keys_and_missing_required_options_and_applies_defaults() {
    let (db, file) = java_workspace();
    let options = [
        opt("first", OptionKind::Text, Some("def")),
        opt("second", OptionKind::Text, None),
    ];

    // Unknown key is refused.
    let err = checked(
        db.db(),
        file,
        &options,
        &answers_of(&[("second", "ok"), ("bogus", "1")]),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        TransactionError::InvalidOption { ref key, ref reason }
            if key == "bogus" && reason.contains("no such option")
    ));

    // Missing required option without default is refused.
    let err = checked(db.db(), file, &options, &answers_of(&[])).unwrap_err();
    assert!(matches!(
        err,
        TransactionError::InvalidOption { ref key, ref reason }
            if key == "second" && reason.contains("needs a value")
    ));

    // Default fills in when omitted.
    let complete = checked(db.db(), file, &options, &answers_of(&[("second", "given")])).unwrap();
    assert_eq!(complete.get("first").map(SmolStr::as_str), Some("def"));
    assert_eq!(complete.get("second").map(SmolStr::as_str), Some("given"));

    // Explicit value overrides default.
    let overridden = checked(
        db.db(),
        file,
        &options,
        &answers_of(&[("first", "custom"), ("second", "")]),
    )
    .unwrap();
    assert_eq!(overridden.get("first").map(SmolStr::as_str), Some("custom"));
    assert_eq!(overridden.get("second").map(SmolStr::as_str), Some(""));
}

#[test]
fn checked_choice_option_validates_empty_valid_and_invalid_choices() {
    let (db, file) = java_workspace();

    // Empty choice list refuses any answer.
    let empty_choice = [opt("mode", OptionKind::Choice(Vec::new()), None)];
    let err = checked(db.db(), file, &empty_choice, &answers_of(&[("mode", "a")])).unwrap_err();
    assert!(matches!(
        err,
        TransactionError::InvalidOption { ref key, .. } if key == "mode"
    ));

    // Non-empty choice list accepts listed members and rejects unlisted ones.
    let choices = [opt(
        "vis",
        OptionKind::Choice(vec![
            SmolStr::new_static("public"),
            SmolStr::new_static("private"),
        ]),
        Some("private"),
    )];
    let default_ok = checked(db.db(), file, &choices, &answers_of(&[])).unwrap();
    assert_eq!(default_ok.get("vis").map(SmolStr::as_str), Some("private"));

    let explicit_ok = checked(db.db(), file, &choices, &answers_of(&[("vis", "public")])).unwrap();
    assert_eq!(explicit_ok.get("vis").map(SmolStr::as_str), Some("public"));

    let err = checked(
        db.db(),
        file,
        &choices,
        &answers_of(&[("vis", "protected")]),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        TransactionError::InvalidOption { ref key, ref reason }
            if key == "vis" && reason.contains("public, private")
    ));
}

#[test]
fn checked_java_type_name_accepts_primitives_arrays_generics_annotations_and_qualifier_args() {
    let (db, file) = java_workspace();
    let options = [opt("ty", OptionKind::TypeName, None)];

    for valid in [
        "int",
        "boolean",
        "double",
        "int[]",
        "int[][]",
        "Foo",
        "  Foo  ",
        "p.Foo",
        "Sub",
        "q.Sub",
        "Foo[]",
        "Box<Foo>",
        "Box<?>",
        "Box<? extends Foo>",
        "Box<? super Bar>",
        "Box<@Ann Foo>",
        "Box<@p.Ann Foo>",
        "Outer<Foo>.Inner<Bar>",
    ] {
        let res = checked(db.db(), file, &options, &answers_of(&[("ty", valid)]));
        assert!(
            res.is_ok(),
            "expected valid Java type {valid:?}, got {res:?}"
        );
    }
}

#[test]
fn checked_java_type_name_rejects_void_wildcards_unknowns_intersections_and_garbage() {
    let (db, file) = java_workspace();
    let options = [opt("ty", OptionKind::TypeName, None)];

    for invalid in [
        "",
        "   ",
        "void",
        "?",
        "UnknownType",
        "p.UnknownType",
        "Box<UnknownType>",
        "Box<? extends UnknownType>",
        "@MissingAnn Foo",
        "Outer<UnknownType>.Inner<Bar>",
        "Outer<Foo>.Inner<UnknownType>",
        "Foo & Bar",
        "Foo Foo,",
        "int + int",
    ] {
        let err = checked(db.db(), file, &options, &answers_of(&[("ty", invalid)]))
            .expect_err(&format!("expected invalid Java type {invalid:?}"));
        assert!(
            matches!(
                err,
                TransactionError::InvalidOption { ref key, ref reason }
                    if key == "ty" && reason.contains("not a type known here")
            ),
            "{invalid:?}: {err:?}"
        );
    }
}

#[test]
fn checked_kotlin_type_name_handles_nullable_function_paren_dnn_and_annotations() {
    let (db, file) = kotlin_workspace();
    let options = [opt("ty", OptionKind::TypeName, None)];

    for valid in [
        "Foo",
        "k.Foo",
        "Other",
        "m.Other",
        "Foo?",
        "(Foo)",
        "(Foo) -> Bar",
        "Foo.(Bar) -> Baz",
        "(@Ann Foo)",
        "Foo & Any",
    ] {
        let res = checked(db.db(), file, &options, &answers_of(&[("ty", valid)]));
        assert!(
            res.is_ok(),
            "expected valid Kotlin type {valid:?}, got {res:?}"
        );
    }

    for invalid in [
        "",
        "NoSuch",
        "NoSuch?",
        "(NoSuch) -> Bar",
        "(Foo) -> NoSuch",
        "@MissingAnn Foo",
        "NoSuch & Any",
        "Foo Bar",
        "val x",
    ] {
        let err = checked(db.db(), file, &options, &answers_of(&[("ty", invalid)]))
            .expect_err(&format!("expected invalid Kotlin type {invalid:?}"));
        assert!(
            matches!(
                err,
                TransactionError::InvalidOption { ref key, .. } if key == "ty"
            ),
            "{invalid:?}: {err:?}"
        );
    }
}

#[test]
fn checked_package_name_validates_java_and_kotlin_packages() {
    let (jdb, jfile) = java_workspace();
    let opts = [opt("pkg", OptionKind::PackageName, None)];

    for valid in ["", "p", "q"] {
        assert!(
            checked(jdb.db(), jfile, &opts, &answers_of(&[("pkg", valid)])).is_ok(),
            "Java package {valid:?}"
        );
    }
    for invalid in ["missing", "p.missing", "p..q", "1bad", "class", "p."] {
        let err = checked(jdb.db(), jfile, &opts, &answers_of(&[("pkg", invalid)]))
            .expect_err(&format!("invalid Java package {invalid:?}"));
        assert!(matches!(
            err,
            TransactionError::InvalidOption { ref key, ref reason }
                if key == "pkg" && reason.contains("no package")
        ));
    }

    let (kdb, kfile) = kotlin_workspace();
    for valid in ["", "k", "m"] {
        assert!(
            checked(kdb.db(), kfile, &opts, &answers_of(&[("pkg", valid)])).is_ok(),
            "Kotlin package {valid:?}"
        );
    }
    for invalid in ["missing", "k..m", "fun"] {
        assert!(checked(kdb.db(), kfile, &opts, &answers_of(&[("pkg", invalid)])).is_err());
    }
}

#[test]
fn checked_class_name_validates_java_and_kotlin_classes() {
    let (jdb, jfile) = java_workspace();
    let opts = [opt("cls", OptionKind::ClassName, None)];

    for valid in ["Foo", "p.Foo", "Sub", "q.Sub", "Outer.Inner"] {
        assert!(
            checked(jdb.db(), jfile, &opts, &answers_of(&[("cls", valid)])).is_ok(),
            "Java class {valid:?}"
        );
    }
    for invalid in [
        "",
        "Missing",
        "p.Missing",
        "int",
        "Foo[]",
        "p..Foo",
        "class",
    ] {
        let err = checked(jdb.db(), jfile, &opts, &answers_of(&[("cls", invalid)]))
            .expect_err(&format!("invalid Java class {invalid:?}"));
        assert!(matches!(
            err,
            TransactionError::InvalidOption { ref key, ref reason }
                if key == "cls" && reason.contains("no class")
        ));
    }

    let (kdb, kfile) = kotlin_workspace();
    for valid in ["Foo", "k.Foo", "Other", "m.Other"] {
        assert!(
            checked(kdb.db(), kfile, &opts, &answers_of(&[("cls", valid)])).is_ok(),
            "Kotlin class {valid:?}"
        );
    }
    for invalid in ["", "Missing", "k.Missing", "Foo?", "fun"] {
        assert!(checked(kdb.db(), kfile, &opts, &answers_of(&[("cls", invalid)])).is_err());
    }
}

#[test]
fn checked_multi_option_validation_reports_failure_on_second_option() {
    let (db, file) = java_workspace();
    let options = [
        opt("first", OptionKind::ClassName, None),
        opt("second", OptionKind::TypeName, None),
        opt("third", OptionKind::PackageName, Some("p")),
    ];

    // All three valid.
    let ok = checked(
        db.db(),
        file,
        &options,
        &answers_of(&[("first", "Foo"), ("second", "Box<Bar>")]),
    )
    .expect("all options valid");
    assert_eq!(ok.len(), 3);
    assert_eq!(ok.get("third").map(SmolStr::as_str), Some("p"));

    // First valid, second invalid -> reports second key.
    let err = checked(
        db.db(),
        file,
        &options,
        &answers_of(&[("first", "Foo"), ("second", "NoSuchType")]),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        TransactionError::InvalidOption { ref key, .. } if key == "second"
    ));
}
