// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax_check_java::text_block::{
        has_inconsistent_indentation, has_trailing_whitespace,
    };

    #[test]
    fn stripped_closing_line_and_content_trailers_count() {
        assert!(!has_trailing_whitespace("        x\n        y\n        "));
        assert!(has_trailing_whitespace("        x  \n        "));
        // A closing delimiter indented deeper than the content.
        assert!(has_trailing_whitespace("    x\n        "));
        // Whitespace before a closing delimiter on the content's line.
        assert!(has_trailing_whitespace("        x    "));
        // A blank line longer than the indentation.
        assert!(has_trailing_whitespace("    x\n      \n    x\n    "));
        assert!(!has_trailing_whitespace("    x\n    \n    x\n    "));
        // With the closing delimiter at the line start nothing is stripped,
        // so a blank line of any length trails.
        assert!(has_trailing_whitespace("    \n"));
        assert!(!has_trailing_whitespace("x\n\n"));
        // A form feed or a vertical tab splits a line, as `\R` does.
        assert!(has_trailing_whitespace("      \u{000C}sss\n      "));
        assert!(!has_trailing_whitespace("      \u{000B}\n      "));
        // An escape sequence isn't whitespace before stripping.
        assert!(!has_trailing_whitespace("    x\\t\n    "));
        assert!(!has_inconsistent_indentation(
            "        x\n          y\n        "
        ));
        assert!(has_inconsistent_indentation("        x\n\t\ty\n        "));
    }
}
