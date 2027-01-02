// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which written annotations are the ones `kotlin.internal` and `kotlin`
//! declare, by the scopes that a Kotlin file resolves a name in.

use vlie_core::Language;
use vlie_declaration_index::{
    has_low_priority_in_overload_resolution, has_only_input_types,
    has_overload_resolution_by_lambda_return_type,
};
use vlie_item_tree::{Annotation, Item, MemberItem};
use vlie_salsa::{Db, FileId, TestDb};

use super::{Archives, ClassFile};

type Check = fn(&dyn Db, Option<FileId>, &[Annotation]) -> bool;

/// Each check with the name of its annotation.
const CHECKS: [(&str, &str, Check); 3] = [
    (
        "kotlin.internal",
        "LowPriorityInOverloadResolution",
        has_low_priority_in_overload_resolution,
    ),
    ("kotlin.internal", "OnlyInputTypes", has_only_input_types),
    (
        "kotlin",
        "OverloadResolutionByLambdaReturnType",
        has_overload_resolution_by_lambda_return_type,
    ),
];

fn annotations(db: &dyn Db, file: FileId) -> &[Annotation] {
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file).unwrap());
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Function(function) => Some(&*function.annotations),
            Item::Class(class) => class.members.iter().find_map(|member| match member {
                MemberItem::Method(method) => Some(&*method.annotations),
                _ => None,
            }),
            _ => None,
        })
        .unwrap()
}

/// A database where the package `other` declares a class of each
/// annotation's name, `empty` declares none of them, and `lib` has its
/// classes in an archive.
fn resolve(texts: &[String], check: Check) -> Vec<bool> {
    let mut fixture = TestDb::new();
    let mut archives = Archives::new();
    let library = CHECKS.map(|(_, class, _)| format!("lib/{class}"));
    let classes: Vec<ClassFile<'_>> = library.iter().map(|name| ClassFile::new(name)).collect();
    archives.add("library.jar", &classes);
    let declared: String = CHECKS
        .map(|(_, class, _)| format!("annotation class {class}\n"))
        .concat();
    fixture.add_kotlin(&format!("package other\n{declared}"));
    fixture.add_kotlin("package empty\nannotation class Unrelated");
    let files: Vec<FileId> = texts
        .iter()
        .map(|text| fixture.add_kotlin(text).1)
        .collect();
    fixture.seal_workspace();
    archives.install(&mut fixture);
    let db = fixture.db();
    files
        .into_iter()
        .map(|file| check(db, Some(file), annotations(db, file)))
        .collect()
}

/// Explicit imports come first, then the file's package, the star imports
/// and the default ones. `{p}` and `{c}` stand for the package and the class
/// of the annotation.
#[test]
fn a_simple_name_is_bound_by_the_nearest_scope() {
    for (package, class, check) in CHECKS {
        // Kotlin imports `kotlin` by default, but not `kotlin.internal`.
        let by_default = package == "kotlin";
        let cases = [
            ("@{c} fun f() {}", by_default),
            ("import {p}.{c}\n@{c} fun f() {}", true),
            ("import {p}.*\n@{c} fun f() {}", true),
            ("package {p}\n@{c} fun f() {}", true),
            // Another class of the name, from each scope.
            ("import other.{c}\n@{c} fun f() {}", false),
            ("import lib.{c}\n@{c} fun f() {}", false),
            ("package other\n@{c} fun f() {}", false),
            ("package lib\n@{c} fun f() {}", false),
            ("import other.*\n@{c} fun f() {}", false),
            ("import lib.*\n@{c} fun f() {}", false),
            // The nearer scope decides where two have the name.
            ("import {p}.*\nimport other.{c}\n@{c} fun f() {}", false),
            ("import other.*\nimport {p}.{c}\n@{c} fun f() {}", true),
            ("package other\nimport {p}.*\n@{c} fun f() {}", false),
            ("package other\nimport {p}.{c}\n@{c} fun f() {}", true),
            ("package {p}\nimport other.*\n@{c} fun f() {}", true),
            // Two star imports of it are ambiguous, and one without it is
            // no second.
            ("import {p}.*\nimport other.*\n@{c} fun f() {}", false),
            ("import lib.*\nimport {p}.*\n@{c} fun f() {}", false),
            ("import {p}.*\nimport empty.*\n@{c} fun f() {}", true),
            ("package empty\nimport {p}.*\n@{c} fun f() {}", true),
            // The annotation beside it is none.
            ("import {p}.*\n@Deprecated(\"\") fun f() {}", false),
            ("import {p}.*\nfun f() {}", false),
            ("import {p}.*\n@Deprecated(\"\") @{c} fun f() {}", true),
        ];
        let texts = cases.map(|(text, _)| text.replace("{p}", package).replace("{c}", class));
        let found = resolve(&texts, check);
        for ((text, found), (_, expected)) in texts.iter().zip(found).zip(cases) {
            assert_eq!(found, expected, "{text}");
        }
    }
}

/// An alias import binds the alias, and takes the class's own name out of
/// the package and the star imports that would have it.
#[test]
fn an_alias_replaces_the_name_of_its_class() {
    for (package, class, check) in CHECKS {
        let cases = [
            ("import {p}.{c} as Short\n@Short fun f() {}", true),
            ("import other.{c} as Short\n@Short fun f() {}", false),
            ("import {p}.Other as {c}\n@{c} fun f() {}", false),
            ("import {p}.{c} as Short\n@Other fun f() {}", false),
            ("import {p}.{c} as Short\n@{c} fun f() {}", false),
            (
                "import {p}.{c} as Short\nimport {p}.*\n@{c} fun f() {}",
                false,
            ),
            (
                "package {p}\nimport {p}.{c} as Short\n@{c} fun f() {}",
                false,
            ),
            (
                "import {p}.{c} as Short\nimport {p}.{c}\n@{c} fun f() {}",
                true,
            ),
            // The other class is out of the way then.
            (
                "import other.{c} as Short\nimport other.*\nimport {p}.*\n@{c} fun f() {}",
                true,
            ),
            (
                "package other\nimport other.{c} as Short\nimport {p}.*\n@{c} fun f() {}",
                true,
            ),
            (
                "import other.Gone as Short\nimport other.*\nimport {p}.*\n@{c} fun f() {}",
                false,
            ),
        ];
        let texts = cases.map(|(text, _)| text.replace("{p}", package).replace("{c}", class));
        let found = resolve(&texts, check);
        for ((text, found), (_, expected)) in texts.iter().zip(found).zip(cases) {
            assert_eq!(found, expected, "{text}");
        }
    }
}

/// A class file and a qualified use name the class in full, so they need no
/// scope. A simple name needs the Kotlin file that holds it.
#[test]
fn a_qualified_name_needs_no_file() {
    for (package, class, check) in CHECKS {
        let mut fixture = TestDb::new();
        let qualified = [
            (format!("@{package}.{class} fun f() {{}}"), true),
            (format!("@other.{class} fun f() {{}}"), false),
            (format!("@{package}.deeper.{class} fun f() {{}}"), false),
            (format!("@{package}.Other fun f() {{}}"), false),
            (format!("@internal.{class} fun f() {{}}"), false),
        ];
        let files: Vec<FileId> = qualified
            .iter()
            .map(|(text, _)| fixture.add_kotlin(text).1)
            .collect();
        let (_, simple) = fixture.add_kotlin(&format!("import {package}.*\n@{class} fun f() {{}}"));
        let (_, java) = fixture.add_file_lang(
            &format!("import {package}.*; class C {{ @{class} void f() {{}} }}"),
            Language::Java,
        );
        fixture.seal_workspace();
        let db = fixture.db();
        for (file, (text, expected)) in files.into_iter().zip(qualified) {
            for source in [None, Some(file), Some(java), Some(FileId::new(99))] {
                assert_eq!(check(db, source, annotations(db, file)), expected, "{text}");
            }
        }
        let written = annotations(db, simple);
        for (source, expected) in [
            (Some(simple), true),
            (None, false),
            (Some(java), false),
            (Some(FileId::new(99)), false),
        ] {
            assert_eq!(
                check(db, source, written),
                expected,
                "{class} in {source:?}"
            );
        }
        assert!(!check(db, Some(java), annotations(db, java)));
    }
}

/// A class added to the file's package takes the name over, and gives it
/// back when it goes.
#[test]
fn a_declaration_elsewhere_changes_the_answer() {
    let mut fixture = TestDb::new();
    let (other, _) = fixture.add_kotlin("package p");
    let (_, file) =
        fixture.add_kotlin("package p\nimport kotlin.internal.*\n@OnlyInputTypes fun f() {}");
    fixture.seal_workspace();
    for (text, expected) in [
        ("package p", true),
        ("package p\nannotation class OnlyInputTypes", false),
        ("package q\nannotation class OnlyInputTypes", true),
    ] {
        fixture.set_file_text(other, text);
        let db = fixture.db();
        let found = has_only_input_types(db, Some(file), annotations(db, file));
        assert_eq!(found, expected, "{text}");
    }
}
