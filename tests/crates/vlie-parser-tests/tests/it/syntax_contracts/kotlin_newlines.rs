// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_parser_kotlin::parse_kotlin_raw;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax_kind::SyntaxKind;

    #[test]
    fn a_colon_continues_and_the_end_of_the_file_does_not() {
        let continued = parse_kotlin_raw("val x\n: Int = 1\n", ParseMode::Full);
        assert!(continued.errors.is_empty(), "{:?}", continued.errors);
        assert!(
            continued
                .cst()
                .descendants()
                .any(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        );

        let eof = parse_kotlin_raw("fun f() { val x = a\n", ParseMode::Full);
        assert_eq!(eof.cst().text().to_string(), "fun f() { val x = a\n");
        assert!(!eof.errors.is_empty());
    }
}
