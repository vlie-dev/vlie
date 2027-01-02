// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a simple or qualified Kotlin type name means through the file's
//! imports, in a class header and in a body. Each answer is the one kotlinc
//! 2.5.0 gives the same name beside the same declarations.

use vlie_declaration_resolution::{file_import_map, resolve_type_ref_to_id, resolved_superclass};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::TestDb;

const KOTLIN: &[&str] = &[
    "package a\n\
     open class Dup\n\
     open class Only { open class In }\n\
     open class String\n\
     open class Deprecated\n\
     typealias Al = Only\n\
     private open class Vis\n\
     open class pkg { open class Inner }",
    "package b\nopen class Dup\nopen class Vis",
    "package v\nopen class Dup\nopen class String",
    "package pkg\nopen class Inner\nopen class Top",
    "package kotlin\nopen class Deprecated",
];

const JAVA: &[&str] = &[
    "package java.lang; public class Deprecated {}",
    "package java.lang; public class Runnable {}",
];

/// Check that after the package and imports `head`, the type `name` is
/// `class`, or no class for `-`.
fn check(cases: &[(&str, &str, &str)]) {
    let mut wrong = Vec::new();
    for &(head, name, class) in cases {
        let mut db = TestDb::new();
        for source in KOTLIN {
            db.add_kotlin(source);
        }
        for source in JAVA {
            db.add_java(source);
        }
        let (file, _) = db.add_kotlin(&format!("{head}; class Probe : {name}()"));
        db.seal_workspace();
        let package = head
            .trim_start_matches("package ")
            .split(';')
            .next()
            .unwrap();
        let probe = vlie_declaration_index::resolve_type_id(db.db(), package, "Probe").unwrap();
        let mut path: Vec<Name> = name.split('.').map(Name::new).collect();
        let last = path.pop().expect("a path has a name");
        let map = file_import_map(db.db(), file);
        let body = resolve_type_ref_to_id(db.db(), &map, &TypeRef::named(path, last));
        let header = resolved_superclass(db.db(), probe);
        let [header, body] = [header, body].map(|class| {
            class.map_or_else(|| "-".to_owned(), |class| class.fqn(db.db()).display())
        });
        if header != class || body != class {
            wrong.push(format!(
                "{head} {name}: {class}, header {header}, body {body}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_named_import_comes_before_the_package_and_that_before_star_imports() {
    check(&[
        ("package v; import a.Dup", "Dup", "a.Dup"),
        ("package v; import a.*", "Dup", "v.Dup"),
        ("package w; import a.*", "Dup", "a.Dup"),
        ("package w; import a.*; import b.Dup", "Dup", "b.Dup"),
        ("package w; import a.Only.In", "In", "a.Only.In"),
        ("package w; import a.Only.*", "In", "a.Only.In"),
        // An import that finds nothing leaves the name to the others.
        ("package w; import a.Gone.Dup; import b.*", "Dup", "b.Dup"),
        ("package w; import a.Gone; import b.*", "Gone", "-"),
    ]);
}

#[test]
fn two_classes_of_one_scope_leave_the_name_without_a_class() {
    check(&[
        ("package w; import a.*; import b.*", "Dup", "-"),
        ("package w; import a.Dup; import b.Dup", "Dup", "-"),
        ("package w; import a.Dup; import a.Dup", "Dup", "a.Dup"),
        ("package w; import a.*; import a.*", "Dup", "a.Dup"),
    ]);
}

#[test]
fn a_renamed_class_has_only_its_new_name_in_the_file() {
    check(&[
        ("package w; import a.Dup as Other", "Other", "a.Dup"),
        ("package w; import a.Dup as Other", "Dup", "-"),
        ("package w; import a.*; import a.Dup as Other", "Dup", "-"),
        (
            "package w; import a.*; import b.*; import a.Dup as Other",
            "Dup",
            "b.Dup",
        ),
    ]);
}

/// A class the file can't use is the answer only where no scope gives one it
/// can use.
#[test]
fn a_private_class_of_another_file_gives_way_to_a_visible_one() {
    check(&[
        ("package w; import a.Vis", "Vis", "a.Vis"),
        ("package w; import a.Vis; import b.*", "Vis", "b.Vis"),
        ("package w; import a.*; import b.*", "Vis", "b.Vis"),
        ("package w; import b.*; import a.*", "Vis", "b.Vis"),
    ]);
}

/// kotlinc imports the core types of `kotlin` by name, before the star imports
/// a file writes, and the rest of `java.lang` after them.
#[test]
fn a_default_import_by_name_comes_before_a_written_star_import() {
    check(&[
        ("package w", "String", "kotlin.String"),
        ("package w; import a.*", "String", "kotlin.String"),
        ("package w; import a.String", "String", "a.String"),
        ("package v", "String", "v.String"),
        ("package w", "Deprecated", "kotlin.Deprecated"),
        (
            "package w; import java.lang.*",
            "Deprecated",
            "kotlin.Deprecated",
        ),
        (
            "package w; import java.lang.Deprecated",
            "Deprecated",
            "java.lang.Deprecated",
        ),
        ("package w", "Runnable", "java.lang.Runnable"),
    ]);
}

#[test]
fn a_qualified_name_starts_with_a_class_in_scope_or_a_package() {
    check(&[
        ("package w; import a.*", "Only.In", "a.Only.In"),
        ("package w; import a.Only", "Only.In", "a.Only.In"),
        ("package w", "a.Only.In", "a.Only.In"),
        ("package w", "a.Only.Gone", "-"),
        ("package w", "pkg.Inner", "pkg.Inner"),
        // The class `a.pkg` comes before the package of its name, which still
        // answers for what the class lacks.
        ("package w; import a.*", "pkg.Inner", "a.pkg.Inner"),
        ("package w; import a.*", "pkg.Top", "pkg.Top"),
        // A typealias has no nested classes.
        ("package w; import a.*", "Al", "a.Only"),
        ("package w; import a.*", "Al.In", "-"),
    ]);
}

/// An on-demand import through a typealias brings in no class of the class it
/// stands for, and neither does a named one.
#[test]
fn an_import_through_a_typealias_gives_no_nested_class() {
    check(&[
        ("package w; import a.Only.*", "In", "a.Only.In"),
        ("package w; import a.Al.*", "In", "-"),
        ("package w; import a.Only.In", "In", "a.Only.In"),
        ("package w; import a.Al.In", "In", "-"),
        // It hides no class that another star import gives.
        (
            "package w; import a.Al.*; import pkg.*; import a.Only.*",
            "In",
            "a.Only.In",
        ),
    ]);
}
