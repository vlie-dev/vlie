// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::TargetVersions;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};

use crate::modules::{end_of, offset_of, run_check, slice};

const TRAILING: &str = "JTrailingWhitespaceInTextBlock";
const INDENT: &str = "JInconsistentTextBlockIndentation";

fn trailing(source: &str) -> Vec<Diagnostic> {
    run_check(
        source,
        TRAILING,
        DiagnosticKind::TrailingWhitespaceInTextBlock,
        TargetVersions::default(),
    )
}

fn inconsistent(source: &str) -> Vec<Diagnostic> {
    run_check(
        source,
        INDENT,
        DiagnosticKind::InconsistentTextBlockIndentation,
        TargetVersions::default(),
    )
}

fn wrap_block(content: &str) -> String {
    format!("class A {{ String s = \"\"\"\n{content}\"\"\"; }}")
}

#[test]
fn unicode_escaped_opening_delimiter_keeps_exact_source_span() {
    let cases = [
        (
            "class A { String s = \\u0022\"\"\n    x \n    \"\"\"; }",
            "\\u0022\"\"",
        ),
        (
            "class A { String s = \\uu0022\"\"\n    x \n    \"\"\"; }",
            "\\uu0022\"\"",
        ),
        (
            "class A { String s = \\u0022\\u0022\\u0022\n    x \n    \"\"\"; }",
            "\\u0022\\u0022\\u0022",
        ),
        (
            "class A { String s = \"\\u0022\"\n    x \n    \"\"\"; }",
            "\"\\u0022\"",
        ),
    ];
    for (source, opening) in cases {
        let diagnostics = trailing(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let expected = TextRange::new(offset_of(source, opening), end_of(source, opening));
        assert_eq!(diagnostics[0].range, expected, "{source}");
        assert_eq!(slice(source, diagnostics[0].range), opening, "{source}");
        assert_eq!(diagnostics[0].reported_at(), expected.start(), "{source}");
        assert_eq!(diagnostics[0].checked_at(), None, "{source}");
        assert_eq!(
            diagnostics[0].javac_stage(),
            Some(JavacStage::Parser),
            "{source}"
        );
    }

    // Inconsistent indentation uses the same opening-delimiter span calculation.
    let indent_src = "class A { String s = \\u0022\"\"\n    x\n\t\ty\n    \"\"\"; }";
    let diagnostics = inconsistent(indent_src);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(slice(indent_src, diagnostics[0].range), "\\u0022\"\"");
    assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));
}

#[test]
fn malformed_unclosed_and_empty_text_blocks_emit_no_warnings() {
    let cases = [
        "class A { String s = \"\"\"\n  x ; }",
        "class A { String s = \"\"\"abc\"\"\"; }",
        "class A { String s = \"\"\"abc",
        "class A { String s = \"\"\"\n\"\"\"; }",
    ];
    for source in cases {
        assert!(trailing(source).is_empty(), "trailing: {source}");
        assert!(inconsistent(source).is_empty(), "inconsistent: {source}");
    }
}

#[test]
fn crlf_cr_unicode_line_terminators_and_unicode_separators() {
    // CRLF and bare CR line terminators.
    let crlf_clean = "class A { String s = \"\"\"\r\n    x\r\n    \"\"\"; }";
    let crlf_dirty = "class A { String s = \"\"\"\r\n    x \r\n    \"\"\"; }";
    let cr_clean = "class A { String s = \"\"\"\r    x\r    \"\"\"; }";
    let cr_dirty = "class A { String s = \"\"\"\r    x \r    \"\"\"; }";
    assert!(trailing(crlf_clean).is_empty());
    assert_eq!(trailing(crlf_dirty).len(), 1);
    assert!(trailing(cr_clean).is_empty());
    assert_eq!(trailing(cr_dirty).len(), 1);

    // Unicode-escaped `\u000A` and `\u000D` act as line terminators.
    let esc_lf_clean = "class A { String s = \"\"\"\\u000A    x\\u000A    \"\"\"; }";
    let esc_lf_dirty = "class A { String s = \"\"\"\\u000A    x \\u000A    \"\"\"; }";
    let esc_cr_dirty = "class A { String s = \"\"\"\\u000D    x \\u000D    \"\"\"; }";
    assert!(trailing(esc_lf_clean).is_empty());
    assert_eq!(trailing(esc_lf_dirty).len(), 1);
    assert_eq!(trailing(esc_cr_dirty).len(), 1);

    // `\R` separators (`\u0085`, `\u2028`, `\u2029`) split lines during checking.
    for sep in ['\u{0085}', '\u{2028}', '\u{2029}'] {
        let dirty = wrap_block(&format!("    x {sep}    y\n    "));
        assert_eq!(trailing(&dirty).len(), 1, "sep U+{:04X}", sep as u32);

        let clean = wrap_block(&format!("    x{sep}    y\n    "));
        assert!(trailing(&clean).is_empty(), "sep U+{:04X}", sep as u32);

        let mixed = wrap_block(&format!("    x{sep}\t\t\t\ty\n    "));
        assert_eq!(inconsistent(&mixed).len(), 1, "sep U+{:04X}", sep as u32);
    }
}

#[test]
fn supplementary_surrogate_pairs_respect_utf16_line_length() {
    let with_trailing = wrap_block("    \u{1F600} \n    ");
    assert_eq!(trailing(&with_trailing).len(), 1);

    let without_trailing = wrap_block("    \u{1F600}\n    ");
    assert!(trailing(&without_trailing).is_empty());

    let deep_closing = wrap_block("  \u{1F600} \n    ");
    assert_eq!(trailing(&deep_closing).len(), 1);

    let aligned_surrogate = wrap_block("  \u{1F600}\n  ");
    assert!(trailing(&aligned_surrogate).is_empty());
}

#[test]
fn inconsistent_indentation_covers_escapes_closing_lines_and_blank_blocks() {
    // Exact range, `reported_at`, and `javac_stage`.
    let source = "class A { String s = \"\"\"\n    x\n\t\ty\n    \"\"\"; }";
    let diagnostics = inconsistent(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let expected = TextRange::new(offset_of(source, "\"\"\""), end_of(source, "\"\"\""));
    assert_eq!(diagnostics[0].range, expected);
    assert_eq!(diagnostics[0].reported_at(), expected.start());
    assert_eq!(diagnostics[0].checked_at(), None);
    assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));

    // `\u0009` and `\u0020` translate before checking indentation.
    let esc_mixed = wrap_block("\\u0020\\u0020x\n\\u0009\\u0009y\n\\u0020\\u0020");
    assert_eq!(inconsistent(&esc_mixed).len(), 1);
    let esc_same = wrap_block("\\u0009x\n\ty\n\t");
    assert!(inconsistent(&esc_same).is_empty());

    // Closing delimiter on a content line sets the prefix from that line.
    assert_eq!(inconsistent(&wrap_block("    x\n\t\ty")).len(), 1);
    assert!(inconsistent(&wrap_block("    x\n    y")).is_empty());

    // Closing delimiter using tabs vs spaces and spaces vs tabs.
    assert_eq!(inconsistent(&wrap_block("    x\n\t\t")).len(), 1);
    assert_eq!(inconsistent(&wrap_block("\t\tx\n    ")).len(), 1);

    // Mixed whitespace strictly past the common stripped prefix is fine.
    assert!(inconsistent(&wrap_block("  \tx\n   y\n  ")).is_empty());

    // An all-blank text block has no non-blank line to contradict the prefix.
    let all_blank = wrap_block("    \n\t\t\n  ");
    assert!(inconsistent(&all_blank).is_empty());
    assert_eq!(trailing(&all_blank).len(), 1);
}

#[test]
fn trailing_whitespace_covers_escapes_continuations_and_unicode_spaces() {
    // `\s` prevents trailing whitespace unless actual whitespace follows it.
    assert!(trailing(&wrap_block("    x\\s\n    ")).is_empty());
    assert_eq!(trailing(&wrap_block("    x\\s \n    ")).len(), 1);

    // Line continuation `\` is not trailing whitespace; trailing space after `\` is.
    assert!(trailing(&wrap_block("    x\\\n    y\n    ")).is_empty());
    assert!(trailing(&wrap_block("    x \\\n    y\n    ")).is_empty());
    assert_eq!(trailing(&wrap_block("    x \\ \n    y\n    ")).len(), 1);

    // Non-ASCII Java whitespace (`\u2000`, `\u3000`) counts; NBSPs do not.
    assert_eq!(trailing(&wrap_block("    x\u{2000}\n    ")).len(), 1);
    assert_eq!(trailing(&wrap_block("    x\u{3000}\n    ")).len(), 1);
    assert!(trailing(&wrap_block("    x\u{00A0}\n    ")).is_empty());
    assert!(trailing(&wrap_block("    x\u{2007}\n    ")).is_empty());
    assert!(trailing(&wrap_block("    x\u{202F}\n    ")).is_empty());
}

#[test]
fn non_text_block_literals_are_ignored_and_both_warnings_can_fire_together() {
    let plain = "class A { String s = \"x \"; char c = ' '; int i = 1; Object n = null; }";
    assert!(trailing(plain).is_empty());
    assert!(inconsistent(plain).is_empty());

    // A text block with both trailing whitespace and mixed indentation fires both.
    let both = "class A { String s = \"\"\"\n    x \n\t\ty\n    \"\"\"; }";
    let trail_diags = trailing(both);
    let indent_diags = inconsistent(both);
    assert_eq!(trail_diags.len(), 1, "{trail_diags:?}");
    assert_eq!(indent_diags.len(), 1, "{indent_diags:?}");
    assert_eq!(trail_diags[0].range, indent_diags[0].range);
    assert_eq!(slice(both, trail_diags[0].range), "\"\"\"");
    assert_eq!(trail_diags[0].javac_stage(), Some(JavacStage::Parser));
    assert_eq!(indent_diags[0].javac_stage(), Some(JavacStage::Parser));
}
