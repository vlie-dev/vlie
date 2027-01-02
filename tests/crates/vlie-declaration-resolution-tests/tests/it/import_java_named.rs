// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's single-type imports: what each binds, and what javac reports for it
//! and at which column. Each verdict is javac 25's for the same line beside
//! the same declarations.

use crate::import_support::{JAVA, check_java, java, singles};
use vlie_declaration_resolution::file_import_map;

#[test]
fn a_single_type_import_binds_a_type_of_any_kind_by_its_canonical_name() {
    check_java(&[
        (
            "package u; import p.Open; import p.Open.Pub; import p.Open.Pub.Deep; class U {}",
            &[
                "Deep -> p.Open.Pub.Deep",
                "Open -> p.Open",
                "Pub -> p.Open.Pub",
            ],
            &[],
        ),
        (
            "package u; import p.Open.Inner; import p.Open.Face; import p.Color; class U {}",
            &[
                "Color -> p.Color",
                "Face -> p.Open.Face",
                "Inner -> p.Open.Inner",
            ],
            &[],
        ),
        (
            "package u; import p.Note; import p.Rec; import p.deep.Under; class U {}",
            &["Note -> p.Note", "Rec -> p.Rec", "Under -> p.deep.Under"],
            &[],
        ),
        (
            "package u; import p.Sub.Own; import p.Mine.T; class U {}",
            &["Own -> p.Sub.Own", "T -> p.Mine.T"],
            &[],
        ),
    ]);
}

#[test]
fn an_import_of_a_missing_type_binds_nothing_and_reports_the_whole_name() {
    check_java(&[
        (
            "package u; import p.Gone; class U {}",
            &["Gone -> ?"],
            &["J03001@12 p.Gone"],
        ),
        (
            "package u; import gone.X; class U {}",
            &["X -> ?"],
            &["J03001@12 gone.X"],
        ),
        (
            "package u; import gone.X.Y; class U {}",
            &["Y -> ?"],
            &["J03001@12 gone.X.Y"],
        ),
        (
            "package u; import p.Open.Gone; class U {}",
            &["Gone -> ?"],
            &["J03001@12 p.Open.Gone"],
        ),
        (
            "package u; import p.Open.Gone.Deep; class U {}",
            &["Deep -> ?"],
            &["J03001@12 p.Open.Gone.Deep"],
        ),
        // A field is no type.
        (
            "package u; import p.Open.field; class U {}",
            &["field -> ?"],
            &["J03001@12 p.Open.field"],
        ),
        // No import reaches the unnamed package (JLS 7.5).
        (
            "package u; import Root.In; class U {}",
            &["In -> ?"],
            &["J03001@12 Root.In"],
        ),
        (
            "import Root.In; class U {}",
            &["In -> ?"],
            &["J03001@1 Root.In"],
        ),
    ]);
}

#[test]
fn a_type_reached_through_a_type_that_inherits_it_needs_its_canonical_name() {
    check_java(&[
        (
            "package u; import p.Sub.Pub; class U {}",
            &["Pub -> p.Open.Pub"],
            &["J03005@12 p.Open.Pub"],
        ),
        (
            "package u; import p.Sub.Tag; class U {}",
            &["Tag -> p.Marks.Tag"],
            &["J03005@12 p.Marks.Tag"],
        ),
        (
            "package u; import q.Far.Pub.Deep; class U {}",
            &["Deep -> p.Open.Pub.Deep"],
            &["J03005@12 p.Open.Pub.Deep"],
        ),
        (
            "package p; import p.Sub.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg"],
            &["J03005@12 p.Open.Pkg"],
        ),
    ]);
}

#[test]
fn a_type_the_file_cannot_use_is_reported_where_the_path_selects_it() {
    check_java(&[
        (
            "package u; import p.Open.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg"],
            &["J04006@25 Pkg package-private"],
        ),
        (
            "package u; import p.Open.Prot; class U {}",
            &["Prot -> p.Open.Prot"],
            &["J04006@25 Prot protected"],
        ),
        (
            "package u; import p.Open.Priv; class U {}",
            &["Priv -> p.Open.Priv"],
            &["J04006@25 Priv private"],
        ),
        (
            "package u; import p.Open.Pub.DeepPriv; class U {}",
            &["DeepPriv -> p.Open.Pub.DeepPriv"],
            &["J04006@29 DeepPriv private"],
        ),
        (
            "package u; import p.Hidden; class U {}",
            &["Hidden -> p.Hidden"],
            &["J04006@20 Hidden package-private"],
        ),
        // A file of the package uses all but the private one.
        (
            "package p; import p.Open.Pkg; import p.Open.Prot; import p.Hidden; class U {}",
            &[
                "Hidden -> p.Hidden",
                "Pkg -> p.Open.Pkg",
                "Prot -> p.Open.Prot",
            ],
            &[],
        ),
        (
            "package p; import p.Open.Priv; class U {}",
            &["Priv -> p.Open.Priv"],
            &["J04006@25 Priv private"],
        ),
        // An import stands outside every class, its own file's included.
        (
            "package u; import u.U.In; class U { private static class In {} }",
            &["In -> u.U.In"],
            &["J04006@22 In private"],
        ),
        (
            "package u; import u.U.In; class U { static class In {} }",
            &["In -> u.U.In"],
            &[],
        ),
    ]);
}

#[test]
fn an_import_through_a_class_the_file_cannot_use_binds_only_past_a_top_level_one() {
    check_java(&[
        (
            "package u; import p.Open.Pkg.In; class U {}",
            &["In -> ?"],
            &["J04006@25 Pkg package-private"],
        ),
        (
            "package u; import p.Open.Prot.In; class U {}",
            &["In -> ?"],
            &["J04006@25 Prot protected"],
        ),
        (
            "package p; import p.Open.Priv.In; class U {}",
            &["In -> ?"],
            &["J04006@25 Priv private"],
        ),
        (
            "package p; import p.Open.Pkg.In; class U {}",
            &["In -> p.Open.Pkg.In"],
            &[],
        ),
        (
            "package u; import p.Hidden.In; class U {}",
            &["In -> p.Hidden.In"],
            &["J04006@27 Hidden package-private"],
        ),
    ]);
}

#[test]
fn an_inherited_type_the_subclass_cannot_use_is_inaccessible_and_not_missing() {
    check_java(&[
        (
            "package u; import p.Sub.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg"],
            &["J04006@24 Pkg package-private"],
        ),
        (
            "package u; import p.Sub.Prot; class U {}",
            &["Prot -> p.Open.Prot"],
            &["J04006@24 Prot protected"],
        ),
        (
            "package u; import p.Sub.Priv; class U {}",
            &["Priv -> p.Open.Priv"],
            &["J04006@24 Priv private"],
        ),
        (
            "package p; import p.Sub.Priv; class U {}",
            &["Priv -> p.Open.Priv"],
            &["J04006@24 Priv private"],
        ),
        // `q.Far` doesn't inherit it, whichever package asks (JLS 8.5).
        (
            "package u; import q.Far.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg"],
            &["J04006@24 Pkg package-private"],
        ),
        (
            "package p; import q.Far.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg"],
            &["J04006@24 Pkg package-private"],
        ),
        (
            "package p; import q.Far.Pkg.In; class U {}",
            &["In -> ?"],
            &["J04006@24 Pkg package-private"],
        ),
        (
            "package u; import p.Sub.Priv.In; class U {}",
            &["In -> ?"],
            &["J04006@24 Priv private"],
        ),
    ]);
}

#[test]
fn a_type_two_supertypes_declare_is_ambiguous_in_an_import() {
    check_java(&[
        (
            "package u; import p.Amb.T; class U {}",
            &["T -> ?"],
            &["J06003@24"],
        ),
        (
            "package u; import p.Amb.T.Deep; class U {}",
            &["Deep -> ?"],
            &["J06003@24"],
        ),
    ]);
}

#[test]
fn a_type_inherited_through_the_importing_file_is_not_yet_there() {
    check_java(&[
        (
            "package u; import u.K.Pub; class K extends p.Open {}",
            &["Pub -> ?"],
            &["J03001@12 u.K.Pub"],
        ),
        (
            "package u; import u.K.Pub; class K extends p.Open { static class Pub {} }",
            &["Pub -> u.K.Pub"],
            &[],
        ),
        (
            "package u; import u.K.Priv; class K extends p.Open {}",
            &["Priv -> ?"],
            &["J03001@12 u.K.Priv"],
        ),
    ]);
}

#[test]
fn imports_of_two_types_by_one_name_clash_at_the_later_one() {
    check_java(&[
        (
            "package u; import p.Open; import q.Open; class U {}",
            &["Open -> p.Open, q.Open"],
            &["J03003@27 Open"],
        ),
        (
            "package u; import p.Open; import p.Open; class U {}",
            &["Open -> p.Open, p.Open"],
            &[],
        ),
        (
            "package u; import java.util.Map; import p.Open; import q.Open; import p.Open; \
             class U {}",
            &["Map -> ?", "Open -> p.Open, q.Open, p.Open"],
            &[
                "J03001@12 java.util.Map",
                "J03003@49 Open",
                "J03003@64 Open",
            ],
        ),
        // One the file can't use is still a type of the name.
        (
            "package u; import p.Open.Pkg; import q.Open.Pkg; class U {}",
            &["Pkg -> p.Open.Pkg, q.Open.Pkg"],
            &["J04006@25 Pkg package-private", "J03003@31 Pkg"],
        ),
        (
            "package u; import gone.Open; import p.Open; class U {}",
            &["Open -> ?, p.Open"],
            &["J03001@12 gone.Open"],
        ),
    ]);
}

#[test]
fn an_import_clashes_with_another_top_level_type_of_the_file() {
    check_java(&[
        (
            "package u; import p.Open; class Open {}",
            &["Open -> p.Open"],
            &["J03007@12 Open"],
        ),
        (
            "package u; import u.Open; class Open {}",
            &["Open -> u.Open"],
            &[],
        ),
        (
            "package u; import p.Open.Pub; class V { class Pub {} }",
            &["Pub -> p.Open.Pub"],
            &[],
        ),
        (
            "package u; import u.In.In; class In { static class In2 {} }",
            &["In -> ?"],
            &["J03001@12 u.In.In"],
        ),
        (
            "package u; import p.Hidden.In; class In {}",
            &["In -> p.Hidden.In"],
            &["J04006@27 Hidden package-private", "J03007@12 In"],
        ),
        (
            "package u; import p.Open.Gone; class Gone {}",
            &["Gone -> ?"],
            &["J03001@12 p.Open.Gone"],
        ),
        (
            "package u; import p.Hidden; import q.Open; class Hidden {}",
            &["Hidden -> p.Hidden", "Open -> q.Open"],
            &["J04006@20 Hidden package-private", "J03007@12 Hidden"],
        ),
        // javac stops at the clash with the earlier import.
        (
            "package u; import p.Open; import q.Open; class Open {}",
            &["Open -> p.Open, q.Open"],
            &["J03007@12 Open", "J03003@27 Open"],
        ),
    ]);
}

#[test]
fn a_single_type_import_that_binds_keeps_its_place_in_the_list() {
    let (db, file) = java(
        JAVA,
        "package u; import p.*; import p.Gone; import p.Open; import p.Open.Pkg.In; \
         import q.Open; import static p.Open.over; import static p.Open.instance; class U {}",
    );
    let map = file_import_map(db.db(), file);
    assert_eq!(map.resolved_java_singles, [2, 4, 5]);
    assert_eq!(
        singles(db.db(), &map),
        [
            "Gone -> ?",
            "In -> ?",
            "Open -> p.Open, q.Open",
            "instance -> ?",
            "over -> p.Open#over(1), p.Open#over(1)"
        ]
    );
    assert_eq!(map.diagnostics.len(), 4);
}
