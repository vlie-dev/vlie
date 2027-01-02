// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's single-static imports: the members and member types each binds, and
//! what javac 25 reports for the same line beside the same declarations.

use crate::import_support::{JAVA, check_java, java, member};
use vlie_declaration_resolution::{file_import_map, members_imported_from, static_imports};

#[test]
fn a_static_import_binds_every_static_member_of_the_name() {
    check_java(&[
        (
            "package u; import static p.Open.field; import static p.Open.Face; class U {}",
            &["Face -> p.Open.Face", "field -> p.Open#field"],
            &[],
        ),
        // The instance overload and the package-private one stay out.
        (
            "package u; import static p.Open.over; class U {}",
            &["over -> p.Open#over(1), p.Open#over(1)"],
            &[],
        ),
        (
            "package p; import static p.Open.over; class U {}",
            &["over -> p.Open#over(1), p.Open#over(1), p.Open#over(1)"],
            &[],
        ),
        // A field, a method and a class share the name.
        (
            "package u; import static p.Open.Both; class U {}",
            &["Both -> p.Open#Both, p.Open#Both(0), p.Open.Both"],
            &[],
        ),
        (
            "package u; import static p.Color.RED; import static p.Color.pick; class U {}",
            &["RED -> p.Color#RED", "pick -> p.Color#pick(0)"],
            &[],
        ),
        (
            "package u; import static p.Color.valueOf; import static p.Color.values; class U {}",
            &[
                "valueOf -> p.Color#valueOf(1)",
                "values -> p.Color#values(0)",
            ],
            &[],
        ),
        (
            "package u; import static p.Note.LEVEL; import static p.Rec.MAX; class U {}",
            &["LEVEL -> p.Note#LEVEL", "MAX -> p.Rec#MAX"],
            &[],
        ),
        (
            "package u; import static p.Marks.still; import static p.Marks.Tag; class U {}",
            &["Tag -> p.Marks.Tag", "still -> p.Marks#still(0)"],
            &[],
        ),
    ]);
}

#[test]
fn a_static_import_binds_what_the_class_inherits() {
    check_java(&[
        // `Sub.over(int)` hides the one of `Open`, and `Sub.field` the other.
        (
            "package u; import static p.Sub.field; import static p.Sub.over; class U {}",
            &[
                "field -> p.Sub#field",
                "over -> p.Sub#over(1), p.Open#over(1)",
            ],
            &[],
        ),
        (
            "package u; import static p.Sub.Pub; import static p.Sub.MARK; class U {}",
            &["MARK -> p.Marks#MARK", "Pub -> p.Open.Pub"],
            &[],
        ),
        // No class inherits an interface's static method (JLS 8.4.8).
        (
            "package u; import static p.Sub.still; class U {}",
            &["still -> ?"],
            &["J03001@12 p.Sub.still"],
        ),
        (
            "package u; import static p.Amb.m; class U {}",
            &["m -> ?"],
            &["J03001@12 p.Amb.m"],
        ),
        // Only a use of the name is ambiguous, and both classes stay in scope.
        (
            "package u; import static p.Amb.T; class U {}",
            &["T -> p.Left.T, p.Right.T"],
            &[],
        ),
        (
            "package u; import static p.Mine.T; class U {}",
            &["T -> p.Mine.T"],
            &[],
        ),
    ]);
}

#[test]
fn a_static_import_finds_no_member_the_whole_package_cannot_use() {
    let missing = |name: &str| (format!("{name} -> ?"), format!("J03001@12 p.Open.{name}"));
    for name in [
        "instance",
        "pkgField",
        "protField",
        "privField",
        "Pkg",
        "Prot",
        "Priv",
        "Inner",
    ] {
        let (bound, reported) = missing(name);
        check_java(&[(
            &format!("package u; import static p.Open.{name}; class U {{}}"),
            &[&bound],
            &[&reported],
        )]);
    }
    for name in ["instance", "privField", "Priv", "Inner", "gone"] {
        let (bound, reported) = missing(name);
        check_java(&[(
            &format!("package p; import static p.Open.{name}; class U {{}}"),
            &[&bound],
            &[&reported],
        )]);
    }
    check_java(&[
        (
            "package p; import static p.Open.pkgField; import static p.Open.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg", "pkgField -> p.Open#pkgField"],
            &[],
        ),
        (
            "package p; import static p.Open.protField; import static p.Open.Prot; class U {}",
            &["Prot -> p.Open.Prot", "protField -> p.Open#protField"],
            &[],
        ),
        (
            "package u; import static p.Color.ordinal; import static p.Rec.a; class U {}",
            &["a -> ?", "ordinal -> ?"],
            &["J03001@12 p.Color.ordinal", "J03001@43 p.Rec.a"],
        ),
    ]);
}

#[test]
fn a_static_import_needs_a_class_the_file_can_use() {
    check_java(&[
        (
            "package u; import static p.field; class U {}",
            &["field -> ?"],
            &["J03006@12 p"],
        ),
        (
            "package u; import static gone.X.f; class U {}",
            &["f -> ?"],
            &["J03006@12 gone.X"],
        ),
        (
            "package u; import static p.Open.Gone.f; class U {}",
            &["f -> ?"],
            &["J03006@12 p.Open.Gone"],
        ),
        (
            "package u; import static p.Open.Pkg.I; class U {}",
            &["I -> ?"],
            &["J03006@12 p.Open.Pkg", "J04006@32 Pkg package-private"],
        ),
        (
            "package u; import static p.Hidden.H; class U {}",
            &["H -> ?"],
            &["J03006@12 p.Hidden", "J04006@27 Hidden package-private"],
        ),
        (
            "package u; import static q.Far.Pkg.I; class U {}",
            &["I -> ?"],
            &["J03006@12 q.Far.Pkg", "J04006@31 Pkg package-private"],
        ),
        (
            "package u; import static p.Amb.T.x; class U {}",
            &["x -> ?"],
            &["J03006@12 p.Amb.T", "J06003@31"],
        ),
        (
            "package p; import static p.Hidden.H; import static p.Open.Pkg.I; class U {}",
            &["H -> p.Hidden#H", "I -> p.Open.Pkg#I"],
            &[],
        ),
    ]);
}

#[test]
fn a_static_import_names_its_class_canonically() {
    check_java(&[
        (
            "package u; import static p.Sub.Pub.D; class U {}",
            &["D -> p.Open.Pub#D"],
            &["J03005@12 p.Open.Pub"],
        ),
        (
            "package u; import static p.Open.Pub.D; class U {}",
            &["D -> p.Open.Pub#D"],
            &[],
        ),
        // The class of the importing file has no supertypes yet.
        (
            "package u; import static u.K.Pub.D; class K extends p.Open {}",
            &["D -> ?"],
            &["J03006@12 u.K.Pub"],
        ),
        (
            "package u; import static u.K.field; import static u.K.Pub; class K extends p.Open {}",
            &["Pub -> p.Open.Pub", "field -> p.Open#field"],
            &[],
        ),
    ]);
}

#[test]
fn a_statically_imported_type_clashes_as_an_imported_one_does() {
    check_java(&[
        (
            "package u; import static p.Open.Pub; import static q.Open.Pub; class U {}",
            &["Pub -> p.Open.Pub, q.Open.Pub"],
            &[],
        ),
        (
            "package u; import static p.Open.Pub; import q.Open.Pub; class U {}",
            &["Pub -> p.Open.Pub, q.Open.Pub"],
            &["J03003@38 Pub"],
        ),
        (
            "package u; import q.Open.Pub; import static p.Open.Pub; class U {}",
            &["Pub -> q.Open.Pub, p.Open.Pub"],
            &["J03003@31 Pub"],
        ),
        // One of the two types the static import binds is the same.
        (
            "package u; import static p.Amb.T; import p.Right.T; class U {}",
            &["T -> p.Left.T, p.Right.T, p.Right.T"],
            &["J03003@35 T"],
        ),
        (
            "package u; import static p.Open.Pub; import p.Open.Pub; class U {}",
            &["Pub -> p.Open.Pub, p.Open.Pub"],
            &[],
        ),
        (
            "package u; import static p.Open.Pub; class Pub {}",
            &["Pub -> p.Open.Pub"],
            &["J03007@12 Pub"],
        ),
        (
            "package u; import static p.Open.Pub; import static q.Open.Pub; class Pub {}",
            &["Pub -> p.Open.Pub, q.Open.Pub"],
            &["J03007@12 Pub", "J03007@38 Pub"],
        ),
        (
            "package u; import static p.Open.Both; class Both {}",
            &["Both -> p.Open#Both, p.Open#Both(0), p.Open.Both"],
            &["J03007@12 Both"],
        ),
        // A field and a class never clash.
        (
            "package u; import static p.Open.field; class field {}",
            &["field -> p.Open#field"],
            &[],
        ),
        (
            "package u; import static u.U.In; class U { static class In {} }",
            &["In -> u.U.In"],
            &[],
        ),
        (
            "package u; import static u.U.In; class U { static class In {} } class In {}",
            &["In -> u.U.In"],
            &["J03007@12 In"],
        ),
    ]);
}

/// The members an import of a class binds, asked for without the import.
#[test]
fn the_members_imported_from_a_class_are_those_its_static_import_binds() {
    let (db, file) = java(
        JAVA,
        "package u; import static p.Sub.over; import static p.Sub.Pub; class U {}",
    );
    let db = db.db();
    let sub = vlie_declaration_index::resolve_type_id(db, "p", "Sub").unwrap();
    let found = |name: &str| -> Vec<String> {
        members_imported_from(db, file, sub, name)
            .into_iter()
            .map(|id| member(db, file.file_id(db), id.owner, id.index))
            .collect()
    };
    assert_eq!(found("over"), ["p.Sub#over(1)", "p.Open#over(1)"]);
    assert_eq!(found("MARK"), ["p.Marks#MARK"]);
    for no_member in ["Pub", "still", "instance", "pkgField", "gone"] {
        assert_eq!(found(no_member), Vec::<String>::new(), "{no_member}");
    }
}

#[test]
fn the_static_imports_of_a_file_are_listed_with_their_classes_and_names() {
    let (db, file) = java(
        JAVA,
        "package u; import p.Open; import p.Open.*; import static p.Sub.over; \
         import static gone.X.f; import static p.Open.Pub.*; import static p.*; \
         import static p.Open.gone; import module m; class U {}",
    );
    let db = db.db();
    let listed: Vec<String> = static_imports(db, file)
        .into_iter()
        .map(|import| {
            let class = import.class.fqn(db).display();
            match import.names {
                Some((member, name)) => {
                    format!("{class}.{} as {}", member.as_str(), name.as_str())
                }
                None => format!("{class}.*"),
            }
        })
        .collect();
    assert_eq!(
        listed,
        ["p.Sub.over as over", "p.Open.Pub.*", "p.Open.gone as gone"]
    );
    assert!(!file_import_map(db, file).diagnostics.is_empty());
}
