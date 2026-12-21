// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public test utilities for external tools (xtask, benchmarks).

use super::Token;

/// Format a token stream as a human-readable snapshot string.
///
/// Format: `KIND_NAME  LEN  "text"` (aligned columns).
pub fn format_tokens(tokens: &[Token], source: &str) -> String {
    let mut result = String::new();
    let mut offset = 0usize;

    for token in tokens {
        let len = token.len as usize;
        let text = if len == 0 {
            String::new()
        } else {
            source[offset..offset + len]
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        };

        let kind_name = format!("{:?}", token.kind);
        result.push_str(&format!(
            "{:<24} {:>4}  \"{}\"\n",
            kind_name, token.len, text
        ));
        offset += len;
    }

    result
}

/// Format a complete lex output (tokens + diagnostics) as a human-readable snapshot string.
///
/// Example output:
/// ```text
/// TOKEN_KIND              10  "text"
/// ...
///
/// ## Diagnostics
/// CODE      NAME                                MESSAGE                                              RANGE          "text"
/// ...
/// ```
pub fn format_lex_output(output: &super::LexOutput, source: &str) -> String {
    let mut result = format_tokens(&output.tokens, source);

    result.push_str("\n## Diagnostics\n");
    for diag in &output.diagnostics {
        let start = u32::from(diag.range.start());
        let len = u32::from(diag.range.len());
        let text = if len == 0 {
            String::new()
        } else {
            let start_usize = start as usize;
            let end_usize = start_usize + len as usize;
            source[start_usize..end_usize]
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t")
        };
        let range = format!("{}..{}", start, start + len);
        result.push_str(&format!(
            "{:<8}  {:<35}  {:<50}  {:<12}  \"{}\"\n",
            diag.code(),
            diag.kind.name(),
            diag.message(),
            range,
            text
        ));
    }

    result
}

/// Verify the lossless invariant: sum of token lengths == input length.
pub fn assert_lossless(output: &super::LexOutput, input: &str) {
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    assert_eq!(
        total,
        input.len(),
        "lossless invariant violated: sum={total}, input_len={}",
        input.len()
    );
}

/// Verify no token has zero length (synthetic tokens excluded).
pub fn assert_no_empty_tokens(output: &super::LexOutput) {
    for (i, token) in output.tokens.iter().enumerate() {
        if token.len == 0 {
            let kind = token.kind;
            assert!(
                matches!(
                    kind,
                    vlie_common::SyntaxKind::INDENT
                        | vlie_common::SyntaxKind::OUTDENT
                        | vlie_common::SyntaxKind::SIGNIFICANT_NEWLINE
                ),
                "token {i} has zero length: {kind:?}"
            );
        }
    }
}

/// Verify all token kinds are within valid SyntaxKind ranges.
pub fn assert_valid_kinds(output: &super::LexOutput) {
    for (i, token) in output.tokens.iter().enumerate() {
        let v = token.kind as u16;
        assert!(
            v < 0x6000,
            "token {i} has out-of-range kind: {:#06x} ({:?})",
            v,
            token.kind
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::SyntaxKind;

    #[test]
    fn format_tokens_non_empty() {
        let tokens = vec![
            super::super::Token::new(SyntaxKind::IDENT, 5),
            super::super::Token::new(SyntaxKind::WHITESPACE, 1),
            super::super::Token::new(SyntaxKind::EQ, 1),
            super::super::Token::new(SyntaxKind::WHITESPACE, 1),
            super::super::Token::new(SyntaxKind::INT_LITERAL, 3),
        ];
        let source = "hello = 123";
        let formatted = format_tokens(&tokens, source);
        assert!(formatted.contains("IDENT"));
        assert!(formatted.contains("INT_LITERAL"));
        assert!(formatted.contains("\"hello\""));
        assert!(formatted.contains("\"123\""));
    }

    #[test]
    fn format_tokens_newline_escape() {
        let tokens = vec![super::super::Token::new(SyntaxKind::NEWLINE, 1)];
        let source = "\n";
        let formatted = format_tokens(&tokens, source);
        assert!(formatted.contains("\"\\n\""));
    }

    #[test]
    fn assert_lossless_passes_exact_match() {
        let output = super::super::LexOutput {
            tokens: vec![super::super::Token::new(SyntaxKind::IDENT, 5)],
            line_index: crate::LineIndex::new("hello"),
            diagnostics: vec![],
        };
        assert_lossless(&output, "hello");
    }

    #[test]
    #[should_panic(expected = "lossless invariant")]
    fn assert_lossless_panics_on_mismatch() {
        let output = super::super::LexOutput {
            tokens: vec![super::super::Token::new(SyntaxKind::IDENT, 3)],
            line_index: crate::LineIndex::new("hello"),
            diagnostics: vec![],
        };
        assert_lossless(&output, "hello");
    }
}
