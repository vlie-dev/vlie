// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_parameter_edits::change_signature::doc::parameter_tag;

#[test]
fn a_tag_ends_at_the_next_tag_or_the_comment_end() {
    for (comment, name, left) in [
        (
            "/**\n * Runs.\n * @param a first\n *   more\n * @param b second\n */",
            "a",
            "/**\n * Runs.\n * @param b second\n */",
        ),
        (
            "/**\n * Runs.\n * @param a first\n * @param b second\n */",
            "b",
            "/**\n * Runs.\n * @param a first\n */",
        ),
        ("/** @param a first */", "a", "/** */"),
        (
            "/** @param a first\n * @param b second */",
            "a",
            "/** @param b second */",
        ),
        ("/** @param[a] first */", "a", "/** */"),
    ] {
        let mut text = comment.to_owned();
        text.replace_range(parameter_tag(comment, name).unwrap(), "");
        assert_eq!(text, left, "{comment}");
    }
}

#[test]
fn a_tag_of_another_parameter_is_left() {
    for comment in ["/** @param ab x */", "/** a */", "/** @parameter a */", ""] {
        assert_eq!(parameter_tag(comment, "a"), None, "{comment}");
    }
}
