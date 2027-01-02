// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind::*;

use crate::cases::count;

#[test]
fn stripped_closing_line_and_content_trailers_count() {
    for (content, expected) in [
        ("        x\n        y\n        ", 0),
        ("        x  \n        ", 1),
        ("    x\n        ", 1),
        ("        x    ", 1),
        ("    x\n      \n    x\n    ", 1),
        ("    x\n    \n    x\n    ", 0),
        ("    \n", 1),
        ("x\n\n", 0),
        ("      \u{000C}sss\n      ", 1),
        ("      \u{000B}\n      ", 0),
        ("    x\\t\n    ", 0),
        ("    x\\u0020\n    ", 1),
    ] {
        let source = format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}");
        count(
            &source,
            "JTrailingWhitespaceInTextBlock",
            TrailingWhitespaceInTextBlock,
            expected,
        );
    }
}

#[test]
fn indentation_checks_only_the_removed_common_prefix() {
    for (content, expected) in [
        ("        x\n          y\n        ", 0),
        ("        x\n\t\ty\n        ", 1),
        ("\tx\n\ty\n\t", 0),
        (" x\n\ty\n", 0),
        ("    x\n        \n    ", 0),
    ] {
        let source = format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}");
        count(
            &source,
            "JInconsistentTextBlockIndentation",
            InconsistentTextBlockIndentation,
            expected,
        );
    }
}

#[test]
fn whitespace_warning_range_is_the_opening_delimiter() {
    let source = "class A { String s = \"\"\"\n    x \n    \"\"\"; }";
    let diagnostics = crate::cases::check(
        source,
        "JTrailingWhitespaceInTextBlock",
        TrailingWhitespaceInTextBlock,
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1);
    let range = diagnostics[0].range;
    assert_eq!(
        &source[usize::from(range.start())..usize::from(range.end())],
        "\"\"\""
    );
}
