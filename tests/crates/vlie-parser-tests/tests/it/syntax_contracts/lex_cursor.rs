// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_lexing::lexer::cursor::Cursor;

    #[test]
    fn empty_input() {
        let c = Cursor::new("");
        assert!(c.is_eof());
        assert_eq!(c.first(), '\0');
        assert_eq!(c.second(), '\0');
        assert_eq!(c.third(), '\0');
        assert_eq!(c.pos_within_token(), 0);
    }

    #[test]
    fn advance_ascii() {
        let mut c = Cursor::new("abc");
        assert_eq!(c.first(), 'a');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.third(), 'c');
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.pos_within_token(), 1);
        assert_eq!(c.advance(), 'b');
        assert_eq!(c.pos_within_token(), 2);
        assert_eq!(c.advance(), 'c');
        assert_eq!(c.pos_within_token(), 3);
        assert!(c.is_eof());
    }

    #[test]
    fn advance_unicode() {
        let mut c = Cursor::new("aé中");
        assert_eq!(c.advance(), 'a');
        assert_eq!(c.pos_within_token(), 1);
        assert_eq!(c.advance(), 'é');
        assert_eq!(c.pos_within_token(), 3); // é is 2 bytes
        assert_eq!(c.advance(), '中');
        assert_eq!(c.pos_within_token(), 6); // 中 is 3 bytes
        assert!(c.is_eof());
    }

    #[test]
    fn eat_while_predicate() {
        let mut c = Cursor::new("aaabbb");
        c.eat_while(|ch| ch == 'a');
        assert_eq!(c.pos_within_token(), 3);
        assert_eq!(c.first(), 'b');
    }

    #[test]
    fn peek_at_boundaries() {
        let mut c = Cursor::new("ab");
        assert_eq!(c.first(), 'a');
        assert_eq!(c.second(), 'b');
        assert_eq!(c.third(), '\0');
        c.advance();
        assert_eq!(c.first(), 'b');
        assert_eq!(c.second(), '\0');
        c.advance();
        assert_eq!(c.first(), '\0');
        assert!(c.is_eof());
    }
}
