// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `change_signature::doc::parameter_tag` and end-to-end
//! doc-comment tag removal on Java and Kotlin declarations.

use vlie_ide_parameter_edits::change_signature::doc::parameter_tag;

use crate::support::{REMOVE, check};

fn remove_tag(comment: &str, name: &str) -> String {
    let range = parameter_tag(comment, name)
        .unwrap_or_else(|| panic!("expected tag for `{name}` in `{comment}`"));
    let mut out = comment.to_owned();
    out.replace_range(range, "");
    out
}

#[test]
fn mismatched_kdoc_brackets_do_not_match() {
    for comment in [
        "/** @param[a foo */",
        "/** @param a] foo */",
        "/**\n * @param[a foo\n */",
        "/**\n * @param a] foo\n */",
        "/** @param[a */",
        "/** @param[a\n * @param b\n */",
        "/** @param a]*/",
    ] {
        assert_eq!(parameter_tag(comment, "a"), None, "{comment}");
    }
}

#[test]
fn closing_delimiter_immediately_after_name_matches() {
    assert_eq!(remove_tag("/** @param a*/", "a"), "/** */");
    assert_eq!(remove_tag("/** @param[a]*/", "a"), "/** */");
    assert_eq!(remove_tag("/** @param\ta*/", "a"), "/** */");
    assert_eq!(remove_tag("/**   @param   a*/", "a"), "/**   */");
}

#[test]
fn single_line_comment_stops_before_next_at_tag() {
    assert_eq!(
        remove_tag("/** @param a first @param b second */", "a"),
        "/** @param b second */"
    );
    assert_eq!(
        remove_tag("/** @param a first @param b second */", "b"),
        "/** @param a first */"
    );
    assert_eq!(
        remove_tag("/** @param a first @return result */", "a"),
        "/** @return result */"
    );
    assert_eq!(
        remove_tag("/** @param[a] first @param[b] second */", "a"),
        "/** @param[b] second */"
    );
    assert_eq!(
        remove_tag("/** @param[a] first @throws IOException */", "a"),
        "/** @throws IOException */"
    );
    assert_eq!(
        remove_tag("/** @param a one @param b two @param c three */", "a"),
        "/** @param b two @param c three */"
    );
}

#[test]
fn tabs_and_multiple_spaces_between_param_and_name() {
    assert_eq!(
        remove_tag("/**\n * @param\ta tabbed\n * @param b next\n */", "a"),
        "/**\n * @param b next\n */"
    );
    assert_eq!(
        remove_tag("/**\n * @param\t\t  a spaced\n * @param b next\n */", "a"),
        "/**\n * @param b next\n */"
    );
    assert_eq!(
        remove_tag("/**\n\t*\t@param   a   desc\n\t*\t@return value\n\t*/", "a"),
        "/**\n\t*\t@return value\n\t*/"
    );
    assert_eq!(remove_tag("/**\t@param\ta\tdesc */", "a"), "/**\t*/");
}

#[test]
fn crlf_line_endings_preserve_remaining_lines() {
    assert_eq!(
        remove_tag(
            "/**\r\n * Summary.\r\n * @param a first\r\n *   continued\r\n * @param b second\r\n */",
            "a"
        ),
        "/**\r\n * Summary.\r\n * @param b second\r\n */"
    );
    assert_eq!(
        remove_tag("/**\r\n * @param a first\r\n * @param b second\r\n */", "b"),
        "/**\r\n * @param a first\r\n */"
    );
    assert_eq!(
        remove_tag("/** @param a first\r\n * @param b second */", "a"),
        "/** @param b second */"
    );
    assert_eq!(
        remove_tag("/**\r\n * @param[a] first\r\n * @return out\r\n */", "a"),
        "/**\r\n * @return out\r\n */"
    );
}

#[test]
fn non_first_line_with_closing_delimiter_on_same_line() {
    assert_eq!(remove_tag("/**\n * @param a desc */", "a"), "/**\n * */");
    assert_eq!(
        remove_tag("/**\n * Summary.\n * @param a desc */", "a"),
        "/**\n * Summary.\n * */"
    );
    assert_eq!(
        remove_tag("/**\n * @param a first\n * @param b second */", "b"),
        "/**\n * @param a first\n * */"
    );
    assert_eq!(
        remove_tag("/**\n * @param a first\n * @param b second */", "a"),
        "/**\n * @param b second */"
    );
    assert_eq!(remove_tag("/**\n * @param[a] desc */", "a"), "/**\n * */");
}

#[test]
fn param_followed_by_return_throws_see_since_and_deprecated() {
    for following in [
        "@return the value",
        "@throws IllegalArgumentException if bad",
        "@exception RuntimeException on error",
        "@see Other#method",
        "@since 1.0",
        "@deprecated use other",
    ] {
        let comment = format!("/**\n * Runs.\n * @param a input\n * {following}\n */");
        let expected = format!("/**\n * Runs.\n * {following}\n */");
        assert_eq!(remove_tag(&comment, "a"), expected, "{following}");
    }
}

#[test]
fn kdoc_bracketed_param_multiline_descriptions() {
    let comment = "\
/**
 * Computes something.
 * @param[a] first line
 *   second line
 *
 *   paragraph two
 * @param[b] other
 */";
    let expected = "\
/**
 * Computes something.
 * @param[b] other
 */";
    assert_eq!(remove_tag(comment, "a"), expected);

    let without_b = "\
/**
 * Computes something.
 * @param[a] first line
 *   second line
 *
 *   paragraph two
 */";
    assert_eq!(remove_tag(comment, "b"), without_b);
}

#[test]
fn kdoc_bracketed_param_without_space_after_bracket() {
    assert_eq!(remove_tag("/** @param[a]desc */", "a"), "/** */");
    assert_eq!(
        remove_tag("/**\n * @param[a]desc\n * @return x\n */", "a"),
        "/**\n * @return x\n */"
    );
}

#[test]
fn malformed_comment_without_closing_delimiter() {
    assert_eq!(remove_tag("/** @param a desc", "a"), "/** ");
    assert_eq!(remove_tag("/**\n * @param a desc", "a"), "/**\n * ");
    assert_eq!(
        remove_tag("/**\n * @param a first\n * @param b second", "a"),
        "/**\n * @param b second"
    );
    assert_eq!(
        remove_tag("/**\n * @param a first\n * @param b second", "b"),
        "/**\n * @param a first\n * "
    );
}

#[test]
fn lines_without_leading_star_still_match_tags() {
    let comment = "/**\n  @param a first\n  @param b second\n */";
    assert_eq!(remove_tag(comment, "a"), "/**\n  @param b second\n */");
    assert_eq!(remove_tag(comment, "b"), "/**\n  @param a first\n */");
}

#[test]
fn leading_whitespace_before_opening_delimiter() {
    let comment = "  /** @param a first */";
    assert_eq!(remove_tag(comment, "a"), "  /** */");
    let multi = "  /**\n   * @param a first\n   * @param b second\n   */";
    assert_eq!(remove_tag(multi, "a"), "  /**\n   * @param b second\n   */");
}

#[test]
fn non_matching_param_tags_return_none() {
    for (comment, name) in [
        ("/** @param */", "a"),
        ("/** @param   */", "a"),
        ("/** @param[] desc */", "a"),
        ("/** @param[ab] desc */", "a"),
        ("/** @param[a_b] desc */", "a"),
        ("/** @param a_b desc */", "a"),
        ("/** @param1 a desc */", "a"),
        ("/** @param(a) desc */", "a"),
        ("/** text @param a desc */", "a"),
        ("/**\n * text @param a desc\n */", "a"),
        ("/** @return a */", "a"),
        ("/** @param a.b desc */", "a"),
        ("/** @param a, desc */", "a"),
        ("/** @param [a] desc */", "a"),
        ("/**\n * @param b desc\n */", "a"),
    ] {
        assert_eq!(parameter_tag(comment, name), None, "{comment}");
    }
}

#[test]
fn param_name_with_empty_description_at_line_end() {
    assert_eq!(
        remove_tag("/**\n * @param a\n * @param b\n */", "a"),
        "/**\n * @param b\n */"
    );
    assert_eq!(
        remove_tag("/**\n * @param a\n * @param b\n */", "b"),
        "/**\n * @param a\n */"
    );
    assert_eq!(remove_tag("/** @param a", "a"), "/** ");
    assert_eq!(remove_tag("/** @param a\n */", "a"), "/** */");
}

#[test]
fn param_tag_with_unicode_text_and_multiple_at_signs_on_line() {
    assert_eq!(
        remove_tag("/** @param a café @param b naïve */", "a"),
        "/** @param b naïve */"
    );
    assert_eq!(
        remove_tag("/** @param a café @return naïve */", "a"),
        "/** @return naïve */"
    );
    assert_eq!(
        remove_tag("/**\n * @param a résumé\n * @param b über\n */", "a"),
        "/**\n * @param b über\n */"
    );
}

#[test]
fn first_line_param_followed_by_next_line_tag() {
    assert_eq!(
        remove_tag("/** @param a first\n *   more\n * @return out\n */", "a"),
        "/** @return out\n */"
    );
    assert_eq!(
        remove_tag("/** @param[a] first\n * @param[b] second\n */", "a"),
        "/** @param[b] second\n */"
    );
}

#[test]
fn removing_parameter_deletes_matching_single_line_javadoc_tag_only() {
    check(
        "A.java",
        "class A {\n    /** @param a first @param b second */\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /** @param b second */\n    int f(int b) { return b; }\n}",
    );
}

#[test]
fn removing_parameter_deletes_matching_kdoc_bracketed_tag() {
    check(
        "a.kt",
        "/**\n * Runs.\n * @param[a] unused\n * @param[b] used\n */\nfun f(a: Int, b: Int): Int = b",
        "a: ",
        REMOVE,
        "/**\n * Runs.\n * @param[b] used\n */\nfun f(b: Int): Int = b",
    );
}

#[test]
fn removing_parameter_keeps_mismatched_bracket_doc_intact() {
    check(
        "a.kt",
        "/** @param[a broken */\nfun f(a: Int, b: Int): Int = b",
        "a: ",
        REMOVE,
        "/** @param[a broken */\nfun f(b: Int): Int = b",
    );
}

#[test]
fn removing_parameter_deletes_closing_delimiter_adjacent_tag() {
    check(
        "A.java",
        "class A {\n    /** @param a*/\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /** */\n    int f(int b) { return b; }\n}",
    );
}

#[test]
fn removing_backticked_kotlin_parameter_matches_unquoted_kdoc_name() {
    check(
        "a.kt",
        "/**\n * @param in unused\n * @param b used\n */\nfun f(`in`: Int, b: Int): Int = b",
        "`in`",
        REMOVE,
        "/**\n * @param b used\n */\nfun f(b: Int): Int = b",
    );
}

#[test]
fn removing_parameter_only_touches_last_doc_comment_before_function() {
    check(
        "A.java",
        "class A {\n    /** @param a unrelated */\n    /**\n     * @param a real\n     * @param b kept\n     */\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /** @param a unrelated */\n    /**\n     * @param b kept\n     */\n    int f(int b) { return b; }\n}",
    );
}

#[test]
fn removing_parameter_with_crlf_javadoc_preserves_other_tags() {
    check(
        "A.java",
        "class A {\r\n    /**\r\n     * @param a drop\r\n     * @param b keep\r\n     * @return sum\r\n     */\r\n    int f(int a, int b) { return b; }\r\n}",
        "a, ",
        REMOVE,
        "class A {\r\n    /**\r\n     * @param b keep\r\n     * @return sum\r\n     */\r\n    int f(int b) { return b; }\r\n}",
    );
}

#[test]
fn parameter_tag_exact_byte_ranges_for_common_shapes() {
    let single = "/** @param a first */";
    assert_eq!(parameter_tag(single, "a"), Some(4..19));

    let pair = "/** @param a first @param b second */";
    assert_eq!(parameter_tag(pair, "a"), Some(4..19));
    assert_eq!(parameter_tag(pair, "b"), Some(19..35));

    let adjacent = "/** @param a*/";
    assert_eq!(parameter_tag(adjacent, "a"), Some(4..12));

    let multi = "/**\n * @param a one\n * @param b two\n */";
    assert_eq!(parameter_tag(multi, "a"), Some(4..20));
    assert_eq!(parameter_tag(multi, "b"), Some(20..36));
}

#[test]
fn parameter_tag_ignores_earlier_block_text_with_at_inside_sentence() {
    let comment = "/**\n * Email user@example.com.\n * @param a first\n * @param b second\n */";
    assert_eq!(
        remove_tag(comment, "a"),
        "/**\n * Email user@example.com.\n * @param b second\n */"
    );

    // Emails and inline `{@link ...}` tags on the same line must not truncate the removed tag.
    assert_eq!(
        remove_tag("/** @param a email a@example.com */", "a"),
        "/** */"
    );
    assert_eq!(remove_tag("/** @param a see {@link Foo} */", "a"), "/** */");
    assert_eq!(
        remove_tag("/** @param a see {@link Foo} @param b keep */", "a"),
        "/** @param b keep */"
    );

    // Exact-output regression through `RemoveParameter` for email and `{@link ...}` in `@param`.
    check(
        "A.java",
        "class A {\n    /** @param a email a@example.com @param b keep */\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /** @param b keep */\n    int f(int b) { return b; }\n}",
    );
    check(
        "A.java",
        "class A {\n    /** @param a see {@link A} @return b */\n    int f(int a, int b) { return b; }\n}",
        "a, ",
        REMOVE,
        "class A {\n    /** @return b */\n    int f(int b) { return b; }\n}",
    );
}

#[test]
fn parameter_tag_handles_starred_blank_lines_inside_description() {
    let comment = "/**\n * @param a line1\n *\n * line2\n * @return r\n */";
    assert_eq!(remove_tag(comment, "a"), "/**\n * @return r\n */");
}

#[test]
fn parameter_tag_handles_multiple_params_with_shared_prefix() {
    let comment = "/**\n * @param value first\n * @param value2 second\n */";
    assert_eq!(
        remove_tag(comment, "value"),
        "/**\n * @param value2 second\n */"
    );
    assert_eq!(
        remove_tag(comment, "value2"),
        "/**\n * @param value first\n */"
    );
}

#[test]
fn parameter_tag_handles_kdoc_nested_same_line_tags() {
    let comment = "/** @param[x] one @param[y] two @return three */";
    assert_eq!(
        remove_tag(comment, "x"),
        "/** @param[y] two @return three */"
    );
    assert_eq!(
        remove_tag(comment, "y"),
        "/** @param[x] one @return three */"
    );
}
