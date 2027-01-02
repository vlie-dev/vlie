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

/// Test both warnings independently and require their exact opening anchor.
fn assert_whitespace(source: &str, trailing: bool, inconsistent: bool) {
    for (owner, code, present) in [
        (
            "JTrailingWhitespaceInTextBlock",
            TrailingWhitespaceInTextBlock,
            trailing,
        ),
        (
            "JInconsistentTextBlockIndentation",
            InconsistentTextBlockIndentation,
            inconsistent,
        ),
    ] {
        let diagnostics = crate::cases::check(source, owner, code, TargetVersions::default());
        assert_eq!(
            diagnostics.len(),
            usize::from(present),
            "{source:?}: {code:?}"
        );
        if present {
            let start = rowan::TextSize::try_from(source.find("\"\"\"").unwrap()).unwrap();
            assert_eq!(
                diagnostics[0].range,
                rowan::TextRange::at(start, 3.into()),
                "{source:?}: {code:?}"
            );
            assert_eq!(diagnostics[0].reported_at(), start, "{source:?}: {code:?}");
        }
    }
}

#[test]
fn unicode_line_splitters_are_independent_of_lexer_line_terminators() {
    // Java String.split("\\R") splits on these in addition to LF/CRLF.
    for separator in ["\u{0085}", "\u{2028}", "\u{2029}", "\u{000B}", "\u{000C}"] {
        for (content, trailing, inconsistent) in [
            (format!("    x{separator}    y\n    "), false, false),
            (format!("    x {separator}    y\n    "), true, false),
            (format!("    x{separator}\ty\n    "), true, true),
            (format!("x{separator}y\n"), false, false),
        ] {
            let source = format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}");
            assert_whitespace(&source, trailing, inconsistent);
        }
    }
}

#[test]
fn supplementary_text_and_unicode_whitespace_use_character_indentation() {
    for (content, trailing, inconsistent) in [
        ("    𐐀\n    ", false, false),
        ("    𐐀 \n    ", true, false),
        ("    😀\u{2003}\n    ", true, false),
        ("    😀\u{00a0}\n    ", false, false),
        ("    😀\u{2007}\n    ", false, false),
        ("    😀\u{202f}\n    ", false, false),
        ("\u{2003}𐐀\n\u{2003}", false, false),
        ("\u{2003}𐐀\n ", false, true),
    ] {
        let source = format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}");
        assert_whitespace(&source, trailing, inconsistent);
    }
}

#[test]
fn escaped_tabs_and_line_terminators_are_translated_before_comparing_indentation() {
    for (content, trailing, inconsistent) in [
        ("\\u0009x\n\ty\n\\u0009", false, false),
        ("\\u0009x\n y\n\\u0009", false, true),
        ("\\u0009x\\u0009\n\\u0009", true, false),
        ("\\u0009x\\t\n\\u0009", false, false),
        ("\\u0009x\\u000d\\u000ay\n", false, false),
        ("\\u0009x \\u000dy\n", true, false),
    ] {
        let source = format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}");
        assert_whitespace(&source, trailing, inconsistent);
    }
}

#[test]
fn incomplete_text_block_lexical_errors_do_not_create_whitespace_warnings() {
    for source in [
        "class A { String s = \"\"\"\n    x ",
        "class A { String s = \"\"\"    ",
        "class A { String s = \"\"\"bad\n    x \n    \"\"\"; }",
    ] {
        assert_whitespace(source, false, false);
    }
    assert_whitespace(
        "class A { String s = \"\"\"\n    x \n    \"\"\"; }",
        true,
        false,
    );
}

#[test]
fn synthetic_text_block_tokens_require_a_legal_opening_line_and_closing_delimiter() {
    use rowan::{GreenNode, GreenToken, NodeOrToken, SyntaxKind as RawKind};
    use vlie_core::{FileId, Language};
    use vlie_syntax::SyntaxNode;
    use vlie_syntax::analysis::{ParentMap, run_checks};
    use vlie_syntax_kind::SyntaxKind as K;

    for (token, expected) in [
        ("\"\"\"bad\n x \n \"\"\"", false),
        ("\"\"\"\n x ", false),
        ("\"\"\" x \"\"\"", false),
        ("\"\"\" \t\x0c\n x \n \"\"\"", true),
    ] {
        let root = SyntaxNode::new_root(GreenNode::new(
            RawKind(K::LITERAL_EXPR as u16),
            [NodeOrToken::Token(GreenToken::new(
                RawKind(K::TEXT_BLOCK as u16),
                token,
            ))],
        ));
        let owner = vlie_syntax_check_java::all_checks()
            .iter()
            .find(|check| check.name() == "JTrailingWhitespaceInTextBlock")
            .unwrap();
        let diagnostics = run_checks(
            &root,
            &ParentMap::build(&root),
            FileId::new(0),
            Language::Java,
            std::slice::from_ref(owner),
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), usize::from(expected), "{token:?}");
        if expected {
            assert_eq!(
                diagnostics[0].range,
                rowan::TextRange::new(0.into(), 3.into())
            );
        }
    }
}
