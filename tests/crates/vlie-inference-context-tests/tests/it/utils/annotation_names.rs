// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class-file name of an annotation against the dotted name that a
//! configuration gives.

use vlie_inference_context::utils::binary_annotation_matches;
use vlie_salsa::TestDb;

use crate::support::context;

/// Whether the annotation that a class file names `written` is the one a
/// configuration names `target`, for a reader of `source`.
fn matches(source: &str, written: &str, target: &str) -> bool {
    let mut db = TestDb::new();
    db.add_kotlin(source);
    let (reader, _) = db.add_kotlin("fun reader() {}");
    db.seal_workspace();
    let db = db.db();
    let ctx = context(db, reader, 0);
    binary_annotation_matches(&ctx, written, target)
}

const ANNOTATIONS: &str = "package p
    annotation class Ann
    annotation class `Ann$V1`
    class Outer {
        annotation class NestedAnn
        class Middle { annotation class Deep; annotation class `De$ep` }
    }
    class `Outer$1` { annotation class `Inner$2` }";

#[test]
fn a_name_without_a_separator_matches_itself_alone() {
    assert!(matches(ANNOTATIONS, "p.Ann", "p.Ann"));
    assert!(!matches(ANNOTATIONS, "p.Ann", "p.Other"));
}

#[test]
fn a_dollar_of_a_top_level_name_separates_nothing() {
    assert!(matches(ANNOTATIONS, "p.Ann$V1", "p.Ann$V1"));
    assert!(!matches(ANNOTATIONS, "p.Ann$V1", "p.Ann.V1"));
}

#[test]
fn a_nested_annotation_matches_its_dotted_name() {
    for (written, target) in [
        ("p.Outer$NestedAnn", "p.Outer.NestedAnn"),
        ("p.Outer$Middle$Deep", "p.Outer.Middle.Deep"),
        ("p.Outer$Middle$De$ep", "p.Outer.Middle.De$ep"),
    ] {
        assert!(matches(ANNOTATIONS, written, target), "{written}");
    }
    assert!(!matches(
        ANNOTATIONS,
        "p.Outer$Middle$De$ep",
        "p.Outer.Middle.De.ep"
    ));
    assert!(!matches(ANNOTATIONS, "p.Outer$NestedAnn", "p.Outer.Ann"));
}

#[test]
fn a_dollar_on_both_levels_stays_where_the_source_wrote_it() {
    assert!(matches(
        ANNOTATIONS,
        "p.Outer$1$Inner$2",
        "p.Outer$1.Inner$2"
    ));
    assert!(!matches(
        ANNOTATIONS,
        "p.Outer$1$Inner$2",
        "p.Outer.1.Inner.2"
    ));
}

#[test]
fn an_annotation_of_the_root_package_is_found_by_its_simple_name() {
    let source = "class Outer { annotation class `A$B` }";
    assert!(matches(source, "Outer$A$B", "Outer.A$B"));
    assert!(!matches(source, "Outer$A$B", "Outer.A.B"));
}

#[test]
fn an_annotation_no_class_declares_reads_each_dollar_as_a_separator() {
    for written in [
        "missing.Outer$Inner",
        "p.Outer$Inner",
        "p.Outer$Middle$Inner",
    ] {
        let dotted = written.replace('$', ".");
        assert!(matches(ANNOTATIONS, written, &dotted), "{written}");
        assert!(!matches(ANNOTATIONS, written, "p.Inner"), "{written}");
    }
}

#[test]
fn a_dollar_at_either_end_of_a_name_separates_no_class() {
    let source = "package p
        class Outer { annotation class `$Lead`; annotation class `Trail$` }";
    for (written, target) in [
        ("p.Outer$$Lead", "p.Outer.$Lead"),
        ("p.Outer$Trail$", "p.Outer.Trail$"),
        ("p.$Gone", "p..Gone"),
        ("p.Gone$", "p.Gone."),
    ] {
        assert!(matches(source, written, target), "{written}");
    }
}
