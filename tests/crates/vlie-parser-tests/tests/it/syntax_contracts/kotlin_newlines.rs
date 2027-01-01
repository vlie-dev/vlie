// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax_kind::SyntaxKind;

    use vlie_parser_kotlin::newlines::is_continuation_op;

    #[test]
    fn a_colon_continues_and_the_end_of_the_file_does_not() {
        assert!(is_continuation_op(SyntaxKind::COLON));
        assert!(!is_continuation_op(SyntaxKind::EOF));
    }
}
