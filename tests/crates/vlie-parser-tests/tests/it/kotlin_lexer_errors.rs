// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for Kotlin lexer progress and losslessness on arbitrary UTF-8
//! mixed with ASCII delimiters (`REQ-1500`, `REQ-1501`, `REQ-8930`).

use proptest::prelude::*;

use vlie_parse_queries::lexer::kotlin::token_stream;

const ASCII_DELIMITERS: &[char] = &[
    '\0', '\t', '\n', '\r', ' ', '!', '"', '#', '$', '%', '&', '\'', '(', ')', '*', '+', ',', '-',
    '.', '/', '0', '1', ':', ';', '<', '=', '>', '?', '@', '[', '\\', ']', '^', '_', '`', 'u', 'x',
    '{', '|', '}', '~',
];

fn mixed_utf8_and_delimiters() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            2 => any::<char>(),
            3 => prop::sample::select(ASCII_DELIMITERS),
        ],
        0..160,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

fn assert_lossless_and_nonempty(input: &str) -> Result<(), TestCaseError> {
    let output = token_stream(input);
    prop_assert!(output.tokens.iter().all(|t| t.len > 0));
    let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
    prop_assert_eq!(total, input.len());
    Ok(())
}

fn assert_scalar_boundaries(input: &str) -> Result<(), TestCaseError> {
    let output = token_stream(input);
    let mut offset = 0usize;
    for token in &output.tokens {
        prop_assert!(token.len > 0);
        prop_assert!(input.is_char_boundary(offset));
        offset += token.len as usize;
        prop_assert!(offset <= input.len());
        prop_assert!(input.is_char_boundary(offset));
    }
    prop_assert_eq!(offset, input.len());
    for diag in &output.diagnostics {
        let start = usize::from(diag.range.start());
        let end = usize::from(diag.range.end());
        prop_assert!(start <= end && end <= input.len());
        prop_assert!(input.is_char_boundary(start));
        prop_assert!(input.is_char_boundary(end));
    }
    Ok(())
}

proptest! {
    #[test]
    fn prop_kt_no_panic_on_all_ascii_bytes(input in mixed_utf8_and_delimiters()) {
        assert_lossless_and_nonempty(&input)?;
    }

    #[test]
    fn prop_kt_lossless_with_error_any_ascii(input in mixed_utf8_and_delimiters()) {
        assert_scalar_boundaries(&input)?;
    }

    #[test]
    fn prop_kt_lossless_progress_on_utf8(input in "\\PC{0,120}") {
        assert_scalar_boundaries(&input)?;
    }
}
