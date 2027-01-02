// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class a written type names through its file's imports. A class header
//! resolves it from the imports as written and a body from the import map, so
//! each row asks both. Every Java answer is javac 25's for the same line
//! beside the same declarations.

use crate::import_support::{JAVA, java};
use vlie_declaration_resolution::{
    aliased_class, file_import_map, on_demand_types, resolve_type_ref_to_id, resolved_superclass,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Language, SourceFile, TestDb};
use vlie_type_model::Nullability;

/// Further declarations for names that one package declares and another one
/// obscures or hides.
const MORE: &[&str] = &[
    "package java.lang; public class Str {}",
    "package r; public class Str {} ",
    "package r; public class Outer { public static class Str {} protected static class Guard {} }",
];

fn type_ref(path: &str) -> TypeRef {
    let mut names: Vec<Name> = path.split('.').map(Name::new).collect();
    let name = names.pop().expect("a path has a name");
    TypeRef::named(names, name)
}

fn named_in_body(db: &TestDb, file: SourceFile, path: &str) -> String {
    let map = file_import_map(db.db(), file);
    resolve_type_ref_to_id(db.db(), &map, &type_ref(path))
        .map_or_else(|| "-".to_owned(), |class| class.fqn(db.db()).display())
}

/// Check that after `head`, the package and imports, the type `name` names
/// `class` in a class header and in a body, or nothing for `-`.
fn check(cases: &[(&str, &str, &str)]) {
    let mut wrong = Vec::new();
    for &(head, name, class) in cases {
        let sources: Vec<&str> = JAVA.iter().chain(MORE).copied().collect();
        let (db, file) = java(&sources, &format!("{head} class Probe extends {name} {{}}"));
        let package = head
            .trim_start_matches("package ")
            .split(';')
            .next()
            .unwrap();
        let probe = vlie_declaration_index::resolve_type_id(db.db(), package, "Probe").unwrap();
        let header = resolved_superclass(db.db(), probe)
            .map_or_else(|| "-".to_owned(), |class| class.fqn(db.db()).display());
        let body = named_in_body(&db, file, name);
        if header != class || body != class {
            wrong.push(format!(
                "{head} {name}: {class}, header {header}, body {body}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_single_import_names_its_class_before_the_package_and_star_imports_do() {
    check(&[
        ("package v; import p.Open.Pub;", "Pub", "p.Open.Pub"),
        ("package v; import static p.Open.Pub;", "Pub", "p.Open.Pub"),
        ("package v; import static p.Sub.Pub;", "Pub", "p.Open.Pub"),
        ("package v; import p.Sub.Pub;", "Pub", "p.Open.Pub"),
        (
            "package w; import v.*; import p.Open.Pub;",
            "Pub",
            "p.Open.Pub",
        ),
        ("package w; import r.Str;", "Str", "r.Str"),
        // The import of another name says nothing of this one.
        ("package v; import p.Open.Face;", "Pub", "v.Pub"),
        ("package v; import static p.Open.over;", "Pub", "v.Pub"),
    ]);
}

#[test]
fn a_class_of_the_package_hides_what_star_imports_bring_in() {
    check(&[
        ("package v; import p.Open.*;", "Pub", "v.Pub"),
        ("package v; import static p.Open.*;", "Pub", "v.Pub"),
        ("package p; import q.*;", "Open", "p.Open"),
        ("package w; import q.*;", "Open", "q.Open"),
        ("package r;", "Str", "r.Str"),
    ]);
}

#[test]
fn a_star_import_brings_in_the_types_the_file_can_use() {
    check(&[
        ("package w; import p.*;", "Sub", "p.Sub"),
        ("package w; import p.Open.*;", "Pub", "p.Open.Pub"),
        ("package w; import p.Open.*;", "Inner", "p.Open.Inner"),
        // `Sub` declares no `Pub`, and only a static import takes what it
        // inherits.
        ("package w; import p.Sub.*;", "Pub", "-"),
        ("package w; import static p.Sub.*;", "Pub", "p.Open.Pub"),
        ("package w; import static p.Marks.*;", "Tag", "p.Marks.Tag"),
        // An inner class is no static member.
        ("package w; import static p.Open.*;", "Inner", "-"),
        ("package w; import p.*;", "Hidden", "-"),
        ("package w; import p.Open.*;", "Pkg", "-"),
        ("package w; import static p.Open.*;", "Prot", "-"),
        ("package w; import p.*;", "Gone", "-"),
        // One the file can't use leaves the name to a later import.
        ("package w; import p.*; import v.*;", "Hidden", "v.Hidden"),
        ("package w; import p.Open.*; import v.*;", "Pkg", "v.Pkg"),
        (
            "package w; import static p.Open.*; import v.*;",
            "Pkg",
            "v.Pkg",
        ),
        ("package w; import p.Sub.*; import v.*;", "Pub", "v.Pub"),
        ("package w; import r.Outer.*;", "Guard", "-"),
        ("package r; import r.Outer.*;", "Guard", "r.Outer.Guard"),
    ]);
}

#[test]
fn two_types_one_tier_of_imports_gives_a_name_leave_it_unresolved() {
    check(&[
        ("package w; import p.*; import q.*;", "Open", "-"),
        ("package w; import static p.Open.*; import v.*;", "Pub", "-"),
        ("package w; import static p.Amb.*;", "T", "-"),
        ("package w; import r.*;", "Str", "-"),
        (
            "package u; import static p.Open.Pub; import static q.Open.Pub;",
            "Pub",
            "-",
        ),
        ("package u; import static p.Amb.T;", "T", "-"),
        ("package u; import p.Open; import q.Open;", "Open", "-"),
        // The same type twice is one type.
        (
            "package w; import p.Open.*; import static p.Sub.*;",
            "Pub",
            "p.Open.Pub",
        ),
        ("package w; import p.*; import p.*;", "Open", "p.Open"),
        (
            "package u; import static p.Sub.Pub; import p.Open.Pub;",
            "Pub",
            "p.Open.Pub",
        ),
    ]);
}

#[test]
fn an_import_that_goes_through_a_class_the_file_cannot_use_gives_no_name() {
    check(&[
        ("package v; import static p.Open.Pkg;", "Pkg", "v.Pkg"),
        ("package v; import p.Open.Pkg.In;", "In", "v.In"),
        ("package v; import static p.Hidden.In;", "In", "v.In"),
        ("package w; import p.Hidden.*; import v.*;", "In", "v.In"),
        (
            "package w; import static p.Hidden.*; import v.*;",
            "In",
            "v.In",
        ),
        ("package w; import p.Open.Pkg.*; import v.*;", "In", "v.In"),
        (
            "package w; import static p.Open.Pkg.*; import v.*;",
            "In",
            "v.In",
        ),
        ("package w; import p.Amb.T;", "T", "-"),
        // The class a single import names is found all the same.
        ("package v; import p.Open.Pkg;", "Pkg", "p.Open.Pkg"),
        ("package v; import p.Hidden;", "Hidden", "p.Hidden"),
        ("package v; import p.Hidden.In;", "In", "p.Hidden.In"),
        ("package p; import p.Open.Pkg.In;", "In", "p.Open.Pkg.In"),
    ]);
}

#[test]
fn a_qualified_name_starts_with_a_type_in_scope_or_else_a_package() {
    check(&[
        (
            "package w; import p.Open;",
            "Open.Pub.Deep",
            "p.Open.Pub.Deep",
        ),
        ("package w; import p.*;", "Sub.Pub", "p.Open.Pub"),
        ("package w;", "p.Open", "p.Open"),
        ("package w;", "p.Sub.Pub.Deep", "p.Open.Pub.Deep"),
        ("package w;", "p.Gone", "-"),
        ("package w; import p.Open;", "Open.Gone", "-"),
        ("package w; import p.Open;", "Open.Gone.Deep", "-"),
        ("package w;", "p.Amb.T", "-"),
        // A type obscures the package of its name (JLS 6.4.2).
        (
            "package w; class p { static class Open {} }",
            "p.Open",
            "w.p.Open",
        ),
        ("package w; class p { static class Open {} }", "p.Sub", "-"),
        // A file of a named package can't name a type of the unnamed one.
        ("package w;", "Root.In", "-"),
    ]);
}

#[test]
fn a_type_that_is_no_class_names_none() {
    let (db, file) = java(JAVA, "package u; import p.Open; class U {}");
    let map = file_import_map(db.db(), file);
    let open = || Box::new(type_ref("Open"));
    for (written, class) in [
        (
            TypeRef::Array {
                element: open(),
                nullable: Nullability::NotNull,
            },
            None,
        ),
        (TypeRef::Error, None),
        (type_ref(""), None),
        (*open(), Some("p.Open")),
    ] {
        let found = resolve_type_ref_to_id(db.db(), &map, &written);
        assert_eq!(
            found.map(|class| class.fqn(db.db()).display()).as_deref(),
            class,
            "{written:?}"
        );
    }
}

#[test]
fn the_types_a_name_can_mean_are_those_of_the_nearest_tier() {
    let sources: Vec<&str> = JAVA.iter().chain(MORE).copied().collect();
    for (head, name, types) in [
        (
            "package w; import p.*; import q.*;",
            "Open",
            vec!["p.Open", "q.Open"],
        ),
        (
            "package w; import r.*;",
            "Str",
            vec!["r.Str", "java.lang.Str"],
        ),
        (
            "package w; import static p.Amb.*;",
            "T",
            vec!["p.Left.T", "p.Right.T"],
        ),
        (
            "package w; import p.Open; import q.*;",
            "Open",
            vec!["p.Open"],
        ),
        (
            "package w; import p.Open; import q.Open;",
            "Open",
            vec!["p.Open", "q.Open"],
        ),
        ("package q; import p.*;", "Open", vec!["q.Open"]),
        ("package w; import p.*;", "Hidden", vec![]),
        ("package w; import p.*;", "Gone", vec![]),
    ] {
        let (db, file) = java(&sources, &format!("{head} class U {{}}"));
        let map = file_import_map(db.db(), file);
        let found: Vec<String> = on_demand_types(db.db(), &map, name)
            .into_iter()
            .map(|class| class.fqn(db.db()).display())
            .collect();
        assert_eq!(found, types, "{head} {name}");
    }
}

/// The types of module imports come after those of the other on-demand
/// imports (JLS 6.4.1), and a compact source file imports `java.base`.
#[test]
fn a_module_import_gives_what_no_other_import_does() {
    let build = |text: &str| {
        let mut db = TestDb::new();
        for (path, source) in [
            (
                "/w/base/module-info.java",
                "module java.base { exports base; }",
            ),
            (
                "/w/base/base/Widget.java",
                "package base; public class Widget {}",
            ),
            (
                "/w/base/base/Only.java",
                "package base; public class Only {}",
            ),
            ("/w/one/module-info.java", "module one { exports one; }"),
            (
                "/w/one/one/Widget.java",
                "package one; public class Widget {}",
            ),
            (
                "/w/other/other/Widget.java",
                "package other; public class Widget {}",
            ),
        ] {
            db.add_file_at(path, source, Language::Java);
        }
        let (file, _) = db.add_file_at("/w/use/Probe.java", text, Language::Java);
        db.seal_workspace();
        (db, file)
    };
    for (head, name, class) in [
        ("import module java.base;", "Widget", "base.Widget"),
        ("import module java.base;", "Only", "base.Only"),
        ("import module java.base; import module one;", "Widget", "-"),
        (
            "import module java.base; import module one; import other.*;",
            "Widget",
            "other.Widget",
        ),
        (
            "import module java.base; import one.Widget;",
            "Widget",
            "one.Widget",
        ),
        (
            "import module java.base; import module java.base;",
            "Widget",
            "base.Widget",
        ),
        ("import module gone;", "Widget", "-"),
        ("", "Widget", "-"),
    ] {
        let (db, file) = build(&format!("{head} class Probe extends {name} {{}}"));
        let probe = vlie_declaration_index::resolve_type_id(db.db(), "", "Probe").unwrap();
        let header = resolved_superclass(db.db(), probe)
            .map_or_else(|| "-".to_owned(), |class| class.fqn(db.db()).display());
        assert_eq!(header, class, "{head} {name}, header");
        assert_eq!(named_in_body(&db, file, name), class, "{head} {name}, body");
    }
    for (text, class) in [
        ("void main() {} class Probe extends Only {}", "base.Only"),
        (
            "class Main { void main() {} } class Probe extends Only {}",
            "-",
        ),
    ] {
        let (db, file) = build(text);
        assert_eq!(named_in_body(&db, file, "Only"), class, "{text}");
    }
}

const ALIASES: &str = "package a\n\
    class Box<T> { class Nested }\n\
    typealias Plain = Box<String>\n\
    typealias Nest = Box.Nested\n\
    typealias Chain = Plain\n\
    typealias Self<T> = T\n\
    typealias Second<A, B> = B\n\
    typealias Fn = (Int, Int) -> Unit\n\
    typealias Ext = suspend String.(Int) -> Unit\n\
    typealias Loop = Back\n\
    typealias Back = Loop\n\
    typealias Lost = Gone";

/// A typealias is the class it stands for, whatever the file imports.
#[test]
fn a_kotlin_typealias_names_the_class_it_expands_to() {
    let mut db = TestDb::new();
    db.add_kotlin(ALIASES);
    db.add_kotlin("package b\nclass Box<T>");
    let (file, _) = db.add_kotlin("package u\nimport a.*\nimport b.Box\nclass U");
    db.seal_workspace();
    let boxed = |name: &str, args: Vec<TypeRef>| match type_ref(name) {
        TypeRef::Named {
            qualifier,
            qualifier_args,
            name,
            nullable,
            ..
        } => TypeRef::Named {
            qualifier,
            qualifier_args,
            name,
            type_args: args.into(),
            nullable,
        },
        other => other,
    };
    let map = file_import_map(db.db(), file);
    for (written, class) in [
        (type_ref("Plain"), Some("a.Box")),
        (type_ref("Nest"), Some("a.Box.Nested")),
        (type_ref("Chain"), Some("a.Box")),
        (type_ref("a.Plain"), Some("a.Box")),
        (boxed("Self", vec![type_ref("Box")]), Some("b.Box")),
        (
            boxed("Self", vec![boxed("Self", vec![type_ref("Box")])]),
            Some("b.Box"),
        ),
        (
            boxed("Second", vec![type_ref("Box"), type_ref("Plain")]),
            Some("a.Box"),
        ),
        (boxed("Second", vec![type_ref("Box")]), None),
        (type_ref("Self"), None),
        (type_ref("Fn"), Some("kotlin.Function2")),
        (type_ref("Ext"), Some("kotlin.coroutines.SuspendFunction2")),
        (type_ref("Loop"), None),
        (type_ref("Lost"), None),
        (type_ref("Gone"), None),
    ] {
        let found = resolve_type_ref_to_id(db.db(), &map, &written);
        assert_eq!(
            found.map(|class| class.fqn(db.db()).display()).as_deref(),
            class,
            "{written:?}"
        );
    }
}

#[test]
fn an_expanded_alias_names_its_class_by_the_qualified_name_alone() {
    let mut db = TestDb::new();
    db.add_kotlin(ALIASES);
    let (_, file) = db.add_kotlin("package u\nimport a.*\nclass U");
    db.seal_workspace();
    for (path, class) in [
        ("a.Box", Some("a.Box")),
        ("a.Box.Nested", Some("a.Box.Nested")),
        ("u.U", Some("u.U")),
        // Without the standard library its core types are modeled.
        ("kotlin.String", Some("kotlin.String")),
        ("b.String", None),
        ("Box", None),
        ("a.Plain", None),
        ("a.Box.Gone", None),
    ] {
        let found = aliased_class(db.db(), file, &type_ref(path));
        assert_eq!(
            found.map(|class| class.fqn(db.db()).display()).as_deref(),
            class,
            "{path}"
        );
    }
    assert_eq!(aliased_class(db.db(), file, &TypeRef::Error), None);
}
