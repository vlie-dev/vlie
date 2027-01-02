// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A value whose enhanced type doesn't fit the enhanced type expected of it.

use vlie_inference_nullability_kotlin::check_enhanced_type_mismatch;

use crate::support::{Code, expr, reported, ty};

/// What is reported of the value `x` of the type `actual` where `expected` is
/// expected.
fn reports(actual: &str, expected: &str) -> Vec<String> {
    let code = Code::kotlin("fun test(x: Any) { x }");
    let mut ctx = code.context();
    let value = expr(&ctx, "x");
    let (actual, expected) = (ty(&ctx, actual), ty(&ctx, expected));
    check_enhanced_type_mismatch(&mut ctx, value, actual, expected);
    reported(&ctx)
}

/// Assert what is reported for each pair of an actual and an expected type.
fn assert_reports(rows: &[(&str, &str, &str, &[&str])]) {
    for (what, actual, expected, reported) in rows {
        assert_eq!(
            reports(actual, expected),
            *reported,
            "{what}: `{actual}` where `{expected}` is expected"
        );
    }
}

#[test]
fn a_value_annotated_as_nullable_is_reported_where_no_null_is_expected() {
    assert_reports(&[
        (
            "the class itself",
            "@Nullable String",
            "String",
            &["type `x` String? / String"],
        ),
        (
            "a superclass",
            "@Nullable Int",
            "Number",
            &["type `x` Int? / Number"],
        ),
        (
            "the top class",
            "@Nullable String",
            "Any",
            &["type `x` String? / Any"],
        ),
        ("a nullable type", "@Nullable String", "String?", &[]),
        ("a nullable superclass", "@Nullable Int", "Number?", &[]),
        ("a platform type", "@Nullable String", "String!", &[]),
    ]);
}

#[test]
fn a_null_is_reported_where_an_annotation_forbids_it() {
    assert_reports(&[
        (
            "a nullable value",
            "String?",
            "@NotNull String",
            &["type `x` String? / String"],
        ),
        (
            "the null literal",
            "Nothing?",
            "@NotNull String",
            &["type `x` Nothing? / String"],
        ),
        (
            "a value annotated as nullable",
            "@Nullable String",
            "@NotNull String",
            &["type `x` String? / String"],
        ),
        ("a non-null value", "String", "@NotNull String", &[]),
        ("a platform value", "String!", "@NotNull String", &[]),
        (
            "a value annotated as non-null",
            "@NotNull String",
            "@NotNull String",
            &[],
        ),
        (
            "an annotated parameter that takes null",
            "String?",
            "@Nullable String",
            &[],
        ),
    ]);
}

#[test]
fn types_without_an_enhancement_are_never_reported() {
    // A mismatch of these is an error of another check.
    assert_reports(&[
        ("a platform value", "String!", "String", &[]),
        ("a nullable value", "String?", "String", &[]),
        ("an unrelated class", "Int", "String", &[]),
        ("a fitting value", "String", "Any", &[]),
    ]);
}

#[test]
fn types_that_already_mismatch_without_the_enhancement_are_not_reported_again() {
    assert_reports(&[
        ("an unrelated class", "@Nullable Int", "String", &[]),
        (
            "an unrelated annotated class",
            "Int",
            "@NotNull String",
            &[],
        ),
        (
            "an argument of another class",
            "@Nullable j.List<Int>",
            "List<String>",
            &[],
        ),
    ]);
}

#[test]
fn an_enhancement_inside_a_type_counts_as_one_at_its_top_does() {
    assert_reports(&[
        (
            "elements annotated as nullable",
            "j.List<@Nullable String>!",
            "List<String>",
            &["type `x` List<String?>! / List<String>"],
        ),
        (
            "nullable elements allowed",
            "j.List<@Nullable String>!",
            "List<String?>",
            &[],
        ),
        (
            "elements that an annotation wants non-null",
            "List<String?>",
            "j.List<@NotNull String>!",
            &["type `x` List<String?> / List<String>!"],
        ),
        (
            "an element two levels down",
            "j.List<j.List<@Nullable String>!>!",
            "List<List<String>>",
            &["type `x` List<List<String?>!>! / List<List<String>>"],
        ),
    ]);
}

#[test]
fn a_collection_annotated_as_unmodifiable_is_reported_where_a_mutable_one_is_expected() {
    assert_reports(&[
        (
            "a list",
            "@Unmodifiable j.List<String>",
            "MutableList<String>",
            &["type `x` List<String>! / MutableList<String>"],
        ),
        (
            "a list as a collection",
            "@Unmodifiable j.List<String>",
            "MutableCollection<String>",
            &["type `x` List<String>! / MutableCollection<String>"],
        ),
        (
            "a map",
            "@Unmodifiable j.Map<String,Int>",
            "MutableMap<String,Int>",
            &["type `x` Map<String, Int>! / MutableMap<String, Int>"],
        ),
        (
            "a read-only list",
            "@Unmodifiable j.List<String>",
            "List<String>",
            &[],
        ),
        (
            "both the null and the missing members",
            "@Nullable @Unmodifiable j.List<String>",
            "MutableList<String>",
            &["type `x` List<String>? / MutableList<String>"],
        ),
    ]);
}

#[test]
fn an_explicit_type_argument_is_reported_as_one_only_when_it_is_the_whole_type() {
    // kotlinc reads the attribute of the two types themselves:
    // `tl(listOf<String?>(null))` for a `List<String>` is a type mismatch.
    assert_reports(&[
        (
            "the value",
            "arg String",
            "String",
            &["argument `x` String? / String"],
        ),
        (
            "the value where an annotation forbids null",
            "arg String",
            "@NotNull String",
            &["argument `x` String? / String"],
        ),
        ("a nullable type", "arg String", "String?", &[]),
        (
            "the element of a list",
            "j.List<arg String>!",
            "List<String>",
            &["type `x` List<String?>! / List<String>"],
        ),
        (
            "the element of a list annotated as nullable",
            "@Nullable j.List<arg String>",
            "List<String>",
            &["type `x` List<String?>? / List<String>"],
        ),
        (
            "the expected type",
            "j.List<@Nullable String>!",
            "arg List<String>",
            &["argument `x` List<String?>! / List<String>?"],
        ),
    ]);
}

#[test]
fn a_type_that_did_not_resolve_is_not_reported() {
    assert_reports(&[
        ("the value", "j.List<error>!", "@NotNull String", &[]),
        ("the value itself", "error", "@NotNull String", &[]),
        ("the expected type", "@Nullable String", "error", &[]),
        (
            "an argument of the expected type",
            "@Nullable j.List<String>",
            "List<error>",
            &[],
        ),
    ]);
}

#[test]
fn a_value_without_source_is_not_reported() {
    // The literals a `for` loop is rewritten with stand nowhere.
    let code = Code::kotlin("fun test(x: Any) { for (a in x) a }");
    let mut ctx = code.context();
    let bare = (ctx.bwsm.body.exprs.iter())
        .map(|(value, _)| value)
        .find(|&value| ctx.expr_diagnostic_range(value).is_empty())
        .expect("an expression without source");
    let (actual, expected) = (ty(&ctx, "@Nullable String"), ty(&ctx, "String"));
    check_enhanced_type_mismatch(&mut ctx, bare, actual, expected);
    assert!(reported(&ctx).is_empty());
    let written = expr(&ctx, "x");
    check_enhanced_type_mismatch(&mut ctx, written, actual, expected);
    assert_eq!(reported(&ctx), ["type `x` String? / String"]);
}
