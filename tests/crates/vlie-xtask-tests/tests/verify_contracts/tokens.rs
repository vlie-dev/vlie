// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use vlie_xtask_verify::codegen::tokens::{Kinds, Language, Token};

    const SOURCE: &str = "\
    /// Any identifier.
    IDENT = 0x0001,
    /// Template entry end (`}` closing a `${`).
    TEMPLATE_ENTRY_END = 0x0112,
    /// `}`
    R_BRACE = 0x0206,
    /// `>>>` (Java unsigned right shift)
    GT_GT_GT = 0x0317,
    /// `class`
    CLASS_KW = 0x0408,
    /// `object`
    KT_OBJECT_KW = 0x0511,
    INT_LITERAL = 0x0100,
";

    fn kind(name: &str) -> Token {
        Token::Kind(name.to_owned())
    }

    #[test]
    fn a_doc_line_gives_a_text_only_when_it_starts_with_it() {
        let kinds = Kinds::parse(SOURCE);
        // Prose that mentions `}` must not take it from R_BRACE: every brace
        // accessor would look for a kind that no brace has.
        assert_eq!(
            kinds.token("}", Language::Java).expect("a token"),
            kind("R_BRACE")
        );
        assert_eq!(
            kinds.token(">>>", Language::Java).expect("a token"),
            kind("GT_GT_GT")
        );
    }

    #[test]
    fn a_keyword_belongs_to_its_language() {
        let kinds = Kinds::parse(SOURCE);
        let word = |text: &str| Token::Word(text.to_owned());
        assert_eq!(
            kinds.token("class", Language::Java).expect("a token"),
            kind("CLASS_KW")
        );
        assert_eq!(
            kinds.token("object", Language::Java).expect("a token"),
            word("object")
        );
        assert_eq!(
            kinds.token("object", Language::Kotlin).expect("a token"),
            kind("KT_OBJECT_KW")
        );
    }

    #[test]
    fn a_name_of_a_kind_stands_for_every_token_of_it() {
        let kinds = Kinds::parse(SOURCE);
        assert_eq!(
            kinds.token("int_literal", Language::Java).expect("a token"),
            kind("INT_LITERAL")
        );
        assert_eq!(
            kinds.token("ident", Language::Java).expect("a token"),
            kind("IDENT")
        );
    }

    #[test]
    fn a_text_that_no_token_has_is_an_error() {
        let error = Kinds::parse(SOURCE)
            .token("=>>", Language::Java)
            .expect_err("no such token");
        assert_eq!(error.to_string(), "no token is written `=>>`");
    }
}
