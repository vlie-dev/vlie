// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's type-import-on-demand, static-import-on-demand and module import
//! declarations: what each brings in, in which order, and what javac 25
//! reports for the same line beside the same declarations.

use crate::import_support::{JAVA, java, reports, stars};
use vlie_declaration_resolution::file_import_map;

/// Check that each file's written on-demand imports bring in the sources and
/// report the diagnostics beside it.
fn check(cases: &[(&str, &[&str], &[&str])]) {
    let mut wrong = Vec::new();
    for &(user, imported, reported) in cases {
        let (db, file) = java(JAVA, user);
        let map = file_import_map(db.db(), file);
        let found = (
            stars(db.db(), &map.on_demand[..map.first_implicit]),
            reports(user, &map.diagnostics),
        );
        if found.0 != imported || found.1 != reported {
            wrong.push(format!(
                "{user}\n  expected {imported:?} {reported:?}\n  found    {:?} {:?}",
                found.0, found.1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_star_import_names_a_package_or_a_type() {
    check(&[
        ("package u; import p.*; class U {}", &["package p"], &[]),
        (
            "package u; import p.deep.*; class U {}",
            &["package p.deep"],
            &[],
        ),
        ("package u; import u.*; class U {}", &["package u"], &[]),
        (
            "package u; import p.Open.*; class U {}",
            &["type p.Open"],
            &[],
        ),
        (
            "package u; import p.Open.Pub.*; class U {}",
            &["type p.Open.Pub"],
            &[],
        ),
        ("package u; import u.U.*; class U {}", &["type u.U"], &[]),
        (
            "package u; import static p.Open.*; class U {}",
            &["static p.Open"],
            &[],
        ),
        (
            "package u; import static p.Open.Pub.*; class U {}",
            &["static p.Open.Pub"],
            &[],
        ),
        (
            "package u; import static p.Sub.*; import p.*; import static p.Marks.*; class U {}",
            &["static p.Sub", "package p", "static p.Marks"],
            &[],
        ),
    ]);
}

#[test]
fn a_star_import_of_nothing_known_is_kept_as_a_package() {
    check(&[
        (
            "package u; import gone.*; class U {}",
            &["package gone"],
            &["J03002@12 gone"],
        ),
        (
            "package u; import p.Gone.*; class U {}",
            &["package p.Gone"],
            &["J03002@12 p.Gone"],
        ),
        (
            "package u; import Root.*; class U {}",
            &["package Root"],
            &["J03002@12 Root"],
        ),
        // The name before the last one is a class, which has no such member.
        (
            "package u; import p.Open.Gone.*; class U {}",
            &["package p.Open.Gone"],
            &["J03001@12 p.Open.Gone"],
        ),
        (
            "package u; import p.Open.Gone.Deep.*; class U {}",
            &["package p.Open.Gone.Deep"],
            &["J03001@12 p.Open.Gone.Deep"],
        ),
    ]);
}

#[test]
fn a_star_import_through_a_class_the_file_cannot_use_imports_nothing() {
    check(&[
        (
            "package u; import p.Open.Pkg.*; class U {}",
            &[],
            &["J04006@25 Pkg package-private"],
        ),
        (
            "package u; import p.Open.Pkg.In.*; class U {}",
            &[],
            &["J04006@25 Pkg package-private"],
        ),
        (
            "package u; import p.Open.Prot.*; class U {}",
            &[],
            &["J04006@25 Prot protected"],
        ),
        (
            "package u; import p.Open.Priv.*; class U {}",
            &[],
            &["J04006@25 Priv private"],
        ),
        (
            "package p; import p.Open.Priv.*; class U {}",
            &[],
            &["J04006@25 Priv private"],
        ),
        (
            "package u; import q.Far.Pkg.*; class U {}",
            &[],
            &["J04006@24 Pkg package-private"],
        ),
        (
            "package p; import p.Open.Pkg.*; import p.Open.Prot.*; import p.Hidden.In.*; \
             class U {}",
            &["type p.Open.Pkg", "type p.Open.Prot", "type p.Hidden.In"],
            &[],
        ),
        // javac reads the name of a hidden top-level class as a package's.
        (
            "package u; import p.Hidden.*; class U {}",
            &[],
            &["J03002@12 p.Hidden"],
        ),
        (
            "package u; import p.Hidden.In.*; class U {}",
            &[],
            &["J03002@12 p.Hidden.In"],
        ),
        (
            "package u; import p.Amb.T.*; class U {}",
            &[],
            &["J06003@24"],
        ),
    ]);
}

#[test]
fn a_static_star_import_through_a_class_the_file_cannot_use_imports_nothing() {
    check(&[
        (
            "package u; import static p.Open.Pkg.*; class U {}",
            &[],
            &["J04006@32 Pkg package-private"],
        ),
        (
            "package u; import static p.Hidden.*; class U {}",
            &[],
            &["J04006@27 Hidden package-private"],
        ),
        (
            "package u; import static p.Hidden.In.*; class U {}",
            &[],
            &["J04006@27 Hidden package-private"],
        ),
        (
            "package u; import static q.Far.Pkg.*; class U {}",
            &[],
            &["J04006@31 Pkg package-private"],
        ),
        (
            "package u; import static p.Amb.T.*; class U {}",
            &[],
            &["J06003@31"],
        ),
        (
            "package p; import static p.Open.Pkg.*; import static p.Hidden.*; class U {}",
            &["static p.Open.Pkg", "static p.Hidden"],
            &[],
        ),
    ]);
}

#[test]
fn a_star_import_through_an_inheriting_type_needs_the_canonical_name() {
    check(&[
        (
            "package u; import p.Sub.Pub.*; class U {}",
            &["type p.Open.Pub"],
            &["J03005@12 p.Open.Pub"],
        ),
        (
            "package u; import static p.Sub.Pub.*; class U {}",
            &["static p.Open.Pub"],
            &["J03005@12 p.Open.Pub"],
        ),
        // The classes of the importing file have no supertypes yet.
        (
            "package u; import u.K.Pub.*; class K extends p.Open {}",
            &["package u.K.Pub"],
            &["J03001@12 u.K.Pub"],
        ),
    ]);
}

/// A static import from a package is no static import, and one from nothing
/// known stays silent, because its class can come from a library the
/// workspace doesn't hold.
#[test]
fn a_static_star_import_from_a_package_is_reported_and_from_nothing_known_is_not() {
    check(&[
        (
            "package u; import static p.*; class U {}",
            &[],
            &["J03006@12 p"],
        ),
        ("package u; import static gone.*; class U {}", &[], &[]),
        ("package u; import static gone.X.*; class U {}", &[], &[]),
        (
            "package u; import static p.Open.Gone.*; class U {}",
            &[],
            &[],
        ),
    ]);
}

#[test]
fn java_lang_is_the_one_implicit_import_and_comes_last() {
    for (user, written) in [
        ("class U {}", 0),
        (
            "package u; import p.*; import static p.Open.*; class U {}",
            2,
        ),
        ("package u; import java.lang.*; class U {}", 1),
    ] {
        let (db, file) = java(JAVA, user);
        let map = file_import_map(db.db(), file);
        assert_eq!(map.first_implicit, written, "{user}");
        assert_eq!(
            stars(db.db(), &map.on_demand[written..]),
            ["package java.lang"],
            "{user}"
        );
        assert!(map.module_on_demand.is_empty(), "{user}");
    }
}
