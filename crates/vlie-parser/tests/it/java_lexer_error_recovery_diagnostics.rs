// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for lexer progress and losslessness on arbitrary UTF-8 input.

use proptest::prelude::*;

use vlie_parser::lexer::java::token_stream;

proptest! {
    #[test]
    fn prop_no_panic_on_all_ascii_bytes(input in "[\\x00-\\x7f]{0,200}") {
        let _ = token_stream(&input);
    }

    #[test]
    fn prop_lossless_with_error_any_ascii(input in "[\\x00-\\x7f]{0,200}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_lossless_progress_on_utf8(input in "\\PC{0,120}") {
        let output = token_stream(&input);
        prop_assert!(output.tokens.iter().all(|t| t.len > 0));
        let total: usize = output.tokens.iter().map(|t| t.len as usize).sum();
        prop_assert_eq!(total, input.len());
    }

    #[test]
    fn prop_is_erroneous_no_panic(input in "[\\x00-\\x7f]{0,100}") {
        let output = token_stream(&input);
        for token in &output.tokens {
            // Should not panic
            let _ = token.is_erroneous();
        }
    }
}
