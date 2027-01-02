// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A simple name looked up in a file's imports: the order of the scopes, the
//! names each on-demand import brings in, and what a hidden or an ambiguous
//! one leaves. Each Java verdict is javac 25's.

use crate::import_support::{JAVA, java, member};
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_resolution::resolve::{ImportLookup, resolve_name_via_import_map};
use vlie_declaration_resolution::{
    Namespace, ResolvedName, file_import_map, java_file_scope, resolve_callable_type_name,
};
use vlie_salsa::{Language, SourceFile, TestDb};

const MORE: &[&str] = &[
    "package m1; public class Tie { } ",
    "package m1; public class Call {}",
    "package m1; public class Two {}",
    "package m2; public class H { public static int Tie; public static void Call() {} \
     public static void each(int a) {} public static int Two; public static void Two() {} }",
    "package m3; public class H { public static int Tie; public static void each() {} \
     static int Hid; }",
];

fn show(db: &TestDb, file: SourceFile, names: &[ResolvedName<'_>]) -> Vec<String> {
    names
        .iter()
        .map(|name| match *name {
            ResolvedName::Type(class) => class.fqn(db.db()).display(),
            ResolvedName::Member {
                owner,
                member_index,
            } => member(db.db(), file.file_id(db.db()), owner, member_index),
            ref other => format!("{other:?}"),
        })
        .collect()
}

fn lookup(ns: Namespace, enforce_visibility: bool) -> ImportLookup {
    ImportLookup {
        ns,
        enforce_visibility,
        default_imports: true,
        use_site: KotlinApiUseSite::Read,
    }
}

fn resolve(db: &TestDb, file: SourceFile, name: &str, asks: ImportLookup) -> Vec<String> {
    let map = file_import_map(db.db(), file);
    let from = file.file_id(db.db());
    let found = resolve_name_via_import_map(db.db(), &map, from, name, asks, &|found| found);
    show(db, file, &found)
}

fn workspace(head: &str) -> (TestDb, SourceFile) {
    let sources: Vec<&str> = JAVA.iter().chain(MORE).copied().collect();
    java(&sources, &format!("{head} class Probe {{}}"))
}

/// Rows of the package and imports, the name, its types and its values.
type Row<'a> = (&'a str, &'a str, &'a [&'a str], &'a [&'a str]);

/// Check each row in each namespace, and that both namespaces together give
/// the values and then the types.
fn check(rows: &[Row<'_>]) {
    for &(head, name, types, values) in rows {
        let (db, file) = workspace(head);
        for (ns, expected) in [
            (Namespace::Type, types.to_vec()),
            (Namespace::Value, values.to_vec()),
            (Namespace::Both, [values, types].concat()),
        ] {
            assert_eq!(
                resolve(&db, file, name, lookup(ns, true)),
                expected,
                "{head} {name} {ns:?}"
            );
        }
    }
}

#[test]
fn a_single_import_answers_before_the_package_and_star_imports() {
    check(&[
        (
            "package v; import static p.Open.Pub; import q.Open.*;",
            "Pub",
            &["p.Open.Pub"],
            &[],
        ),
        (
            "package w; import static p.Open.field; import static p.Sub.*;",
            "field",
            &[],
            &["p.Open#field"],
        ),
        (
            "package w; import static p.Open.Both;",
            "Both",
            &["p.Open.Both"],
            &["p.Open#Both", "p.Open#Both(0)"],
        ),
        ("package v; import p.Open.*;", "Pub", &["v.Pub"], &[]),
        // An import that finds nothing leaves the name to the others.
        ("package v; import p.Gone.Pub;", "Pub", &["v.Pub"], &[]),
    ]);
}

#[test]
fn a_static_star_import_gives_values_and_every_star_import_types() {
    check(&[
        (
            "package w; import static p.Open.*;",
            "field",
            &[],
            &["p.Open#field"],
        ),
        (
            "package w; import static p.Open.*;",
            "over",
            &[],
            &["p.Open#over(1)", "p.Open#over(1)"],
        ),
        (
            "package w; import static p.Sub.*;",
            "MARK",
            &[],
            &["p.Marks#MARK"],
        ),
        (
            "package w; import static p.Open.*;",
            "Both",
            &["p.Open.Both"],
            &["p.Open#Both", "p.Open#Both(0)"],
        ),
        ("package w; import p.Open.*;", "field", &[], &[]),
        ("package w; import p.Open.*;", "Both", &["p.Open.Both"], &[]),
        ("package w; import p.*;", "Open", &["p.Open"], &[]),
        ("package w; import static p.Open.*;", "instance", &[], &[]),
        ("package w; import static p.Open.*;", "pkgField", &[], &[]),
        (
            "package p; import static p.Open.*;",
            "pkgField",
            &[],
            &["p.Open#pkgField"],
        ),
        ("package p; import static p.Open.*;", "privField", &[], &[]),
        // The methods of every static star import overload each other.
        (
            "package w; import static m2.H.*; import static m3.H.*;",
            "each",
            &[],
            &["m2.H#each(1)", "m3.H#each(0)"],
        ),
    ]);
}

/// A variable or method and a type of one name are found apart (JLS 6.5.2), so
/// no import hides what another one gives, in either order.
#[test]
fn a_value_of_one_star_import_leaves_the_type_of_another() {
    check(&[
        (
            "package w; import m1.*; import static m2.H.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
        (
            "package w; import static m2.H.*; import m1.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
        (
            "package w; import m1.*; import static m2.H.*;",
            "Call",
            &["m1.Call"],
            &["m2.H#Call(0)"],
        ),
        (
            "package w; import static m2.H.*; import m1.*;",
            "Call",
            &["m1.Call"],
            &["m2.H#Call(0)"],
        ),
        (
            "package w; import static m2.H.*; import m1.*;",
            "Two",
            &["m1.Two"],
            &["m2.H#Two", "m2.H#Two(0)"],
        ),
        // Nor does a class of the package or of a single import.
        (
            "package m1; import static m2.H.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
        (
            "package m1; import static m2.H.*;",
            "Call",
            &["m1.Call"],
            &["m2.H#Call(0)"],
        ),
        (
            "package w; import m1.Tie; import static m2.H.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
        (
            "package m1; import static m2.H.Tie;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
        (
            "package w; import static m2.H.Tie; import m1.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie"],
        ),
    ]);
}

#[test]
fn two_types_of_star_imports_leave_the_name_without_one() {
    check(&[
        ("package w; import p.*; import q.*;", "Open", &[], &[]),
        ("package w; import static p.Amb.*;", "T", &[], &[]),
        (
            "package w; import p.Open.*; import static p.Sub.*;",
            "Pub",
            &["p.Open.Pub"],
            &[],
        ),
        (
            "package w; import p.*; import v.*;",
            "Hidden",
            &["v.Hidden"],
            &[],
        ),
    ]);
}

/// Each field of two static star imports is a candidate, which makes the use
/// ambiguous, and one field that both reach is one.
#[test]
fn two_fields_of_star_imports_are_both_candidates() {
    check(&[
        (
            "package w; import static p.Left.*; import static p.Right.*;",
            "C",
            &[],
            &["p.Left#C", "p.Right#C"],
        ),
        (
            "package w; import static p.Amb.*;",
            "C",
            &[],
            &["p.Left#C", "p.Right#C"],
        ),
        (
            "package w; import static m2.H.*; import static m3.H.*; import m1.*;",
            "Tie",
            &["m1.Tie"],
            &["m2.H#Tie", "m3.H#Tie"],
        ),
        (
            "package w; import static p.Marks.*; import static p.Sub.*;",
            "MARK",
            &[],
            &["p.Marks#MARK"],
        ),
        (
            "package w; import static m2.H.*; import static m2.H.*;",
            "each",
            &[],
            &["m2.H#each(1)"],
        ),
    ]);
}

/// A lookup that reports the access of what it finds takes a hidden class
/// only where no other import gives one the file can use.
#[test]
fn a_hidden_type_answers_only_without_one_the_file_can_use() {
    for (head, name, hidden, visible) in [
        ("package w; import p.*;", "Hidden", vec!["p.Hidden"], vec![]),
        (
            "package w; import p.*; import v.*;",
            "Hidden",
            vec!["v.Hidden"],
            vec!["v.Hidden"],
        ),
        (
            "package w; import v.*; import p.*;",
            "Hidden",
            vec!["v.Hidden"],
            vec!["v.Hidden"],
        ),
        (
            "package w; import p.Open.*; import v.*;",
            "Pkg",
            vec!["v.Pkg"],
            vec!["v.Pkg"],
        ),
        (
            "package w; import p.Open.*;",
            "Prot",
            vec!["p.Open.Prot"],
            vec![],
        ),
        (
            "package w; import p.Hidden;",
            "Hidden",
            vec!["p.Hidden"],
            vec![],
        ),
        ("package w; import p.*; import q.*;", "Open", vec![], vec![]),
    ] {
        let (db, file) = workspace(head);
        for (enforce, expected) in [(false, hidden), (true, visible)] {
            assert_eq!(
                resolve(&db, file, name, lookup(Namespace::Type, enforce)),
                expected,
                "{head} {name}, enforced {enforce}"
            );
        }
    }
}

/// A caller that rejects what one scope gives is offered the next one's.
#[test]
fn a_rejected_candidate_leaves_the_name_to_the_next_scope() {
    let (db, file) = workspace(
        "package w; import static p.Open.over; import static m2.H.*; import static m3.H.*;",
    );
    let map = file_import_map(db.db(), file);
    let from = file.file_id(db.db());
    let asks = lookup(Namespace::Value, true);
    let ask = |name: &str, rejected: &str| {
        let found = resolve_name_via_import_map(db.db(), &map, from, name, asks, &|mut found| {
            found.retain(|name| {
                !show(&db, file, std::slice::from_ref(name))[0].starts_with(rejected)
            });
            found
        });
        show(&db, file, &found)
    };
    assert_eq!(ask("Tie", "m2"), ["m3.H#Tie"]);
    assert_eq!(ask("Tie", "m3"), ["m2.H#Tie"]);
    assert_eq!(ask("each", "m2"), ["m3.H#each(0)"]);
    assert_eq!(ask("over", "p."), Vec::<String>::new());
}

#[test]
fn the_scope_of_a_java_file_is_every_candidate_of_the_nearest_tier() {
    for (head, name, ns, found) in [
        (
            "package w; import p.*; import q.*;",
            "Open",
            Namespace::Type,
            vec!["p.Open", "q.Open"],
        ),
        (
            "package w; import p.Open; import q.*;",
            "Open",
            Namespace::Type,
            vec!["p.Open"],
        ),
        (
            "package q; import p.*;",
            "Open",
            Namespace::Type,
            vec!["q.Open"],
        ),
        (
            "package w; import p.*; import p.*;",
            "Open",
            Namespace::Both,
            vec!["p.Open"],
        ),
        (
            "package w; import static p.Amb.*;",
            "T",
            Namespace::Type,
            vec!["p.Left.T", "p.Right.T"],
        ),
        ("package w; import p.*;", "Hidden", Namespace::Type, vec![]),
        // A hidden single import leaves the name to the package.
        (
            "package v; import p.Hidden;",
            "Hidden",
            Namespace::Type,
            vec!["v.Hidden"],
        ),
        (
            "package w; import m1.*; import static m2.H.*; import static m3.H.*;",
            "Tie",
            Namespace::Both,
            vec!["m2.H#Tie", "m3.H#Tie", "m1.Tie"],
        ),
        (
            "package w; import m1.*; import static m2.H.*;",
            "Tie",
            Namespace::Value,
            vec!["m2.H#Tie"],
        ),
        (
            "package w; import static p.Open.over;",
            "over",
            Namespace::Type,
            vec![],
        ),
        ("package w; import p.*;", "Gone", Namespace::Both, vec![]),
        (
            "package m1; import static m2.H.*;",
            "Tie",
            Namespace::Both,
            vec!["m2.H#Tie", "m1.Tie"],
        ),
        (
            "package w; import static m2.H.Tie; import static m3.H.*; import m1.*;",
            "Tie",
            Namespace::Both,
            vec!["m2.H#Tie", "m1.Tie"],
        ),
    ] {
        let (db, file) = workspace(head);
        let map = file_import_map(db.db(), file);
        let scope = java_file_scope(db.db(), &map, name, ns);
        assert_eq!(show(&db, file, &scope), found, "{head} {name} {ns:?}");
    }
}

/// Only a type of another on-demand import shadows one of a module import
/// (JLS 6.4.1), and a module import gives no values.
#[test]
fn a_module_import_gives_a_type_beside_a_value_of_its_name() {
    let mut db = TestDb::new();
    for (path, source) in [
        ("/w/one/module-info.java", "module one { exports one; }"),
        (
            "/w/one/one/Widget.java",
            "package one; public class Widget {}",
        ),
        (
            "/w/one/one/Gadget.java",
            "package one; public class Gadget {}",
        ),
        ("/w/one/one/Hidden.java", "package one; class Hidden {}"),
        ("/w/two/module-info.java", "module two { exports two; }"),
        (
            "/w/two/two/Gadget.java",
            "package two; public class Gadget {}",
        ),
        (
            "/w/val/val/H.java",
            "package val; public class H { public static int Widget; }",
        ),
        (
            "/w/typ/typ/Widget.java",
            "package typ; public class Widget {}",
        ),
    ] {
        db.add_file_at(path, source, Language::Java);
    }
    let files: Vec<SourceFile> = [
        "import module one; import static val.H.*;",
        "import module one; import static val.H.*; import typ.*;",
        "import module one; import module two;",
    ]
    .iter()
    .enumerate()
    .map(|(at, imports)| {
        let text = format!("{imports} class U{at} {{}}");
        db.add_file_at(&format!("/w/use{at}/U{at}.java"), &text, Language::Java)
            .0
    })
    .collect();
    db.seal_workspace();
    for (at, name, both, values) in [
        (
            0,
            "Widget",
            vec!["val.H#Widget", "one.Widget"],
            vec!["val.H#Widget"],
        ),
        (
            1,
            "Widget",
            vec!["val.H#Widget", "typ.Widget"],
            vec!["val.H#Widget"],
        ),
        (0, "Gadget", vec!["one.Gadget"], vec![]),
        (2, "Gadget", vec![], vec![]),
        (0, "Hidden", vec![], vec![]),
    ] {
        let file = files[at];
        assert_eq!(
            resolve(&db, file, name, lookup(Namespace::Both, true)),
            both,
            "{name} in {at}"
        );
        assert_eq!(
            resolve(&db, file, name, lookup(Namespace::Value, true)),
            values,
            "value {name} in {at}"
        );
    }
    let map = file_import_map(db.db(), files[0]);
    let scope = java_file_scope(db.db(), &map, "Widget", Namespace::Both);
    assert_eq!(show(&db, files[0], &scope), ["val.H#Widget", "one.Widget"]);
    let map = file_import_map(db.db(), files[2]);
    let scope = java_file_scope(db.db(), &map, "Gadget", Namespace::Type);
    assert_eq!(show(&db, files[2], &scope), ["one.Gadget", "two.Gadget"]);
    // The package-private one answers a lookup that reports its access.
    assert_eq!(
        resolve(&db, files[0], "Hidden", lookup(Namespace::Type, false)),
        ["one.Hidden"]
    );
}

/// The name of a constructor call is a class or a typealias that the file's
/// API version has.
#[test]
fn a_constructor_call_names_a_class_through_the_imports() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package a\nclass Box\ntypealias Crate = Box\n\
         @SinceKotlin(\"99.0\") typealias Later = Box\nfun make() = 1",
    );
    let (named, named_id) = db.add_kotlin(
        "package u\nimport a.Box as B\nimport a.Crate\nimport a.Later\nimport a.make\nclass Own",
    );
    let (starred, starred_id) = db.add_kotlin("package w\nimport a.*");
    db.seal_workspace();
    for (file, id, name, class) in [
        (named, named_id, "B", Some("a.Box")),
        (named, named_id, "Crate", Some("a.Box")),
        (named, named_id, "Later", None),
        (named, named_id, "Own", Some("u.Own")),
        (named, named_id, "make", None),
        (named, named_id, "Box", None),
        (starred, starred_id, "Box", Some("a.Box")),
        (starred, starred_id, "Crate", Some("a.Box")),
        (starred, starred_id, "Later", None),
        (starred, starred_id, "Gone", None),
    ] {
        let map = file_import_map(db.db(), file);
        let found = resolve_callable_type_name(db.db(), &map, id, name);
        assert_eq!(
            found.map(|class| class.fqn(db.db()).display()).as_deref(),
            class,
            "{name}"
        );
    }
}
