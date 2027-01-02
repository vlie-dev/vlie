// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_core::JvmString;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_lexing::lexer::kotlin::{Mode, lex_with, token_stream};
use vlie_lexing::lexer::kotlin_keyword;
use vlie_lexing::lexer::kotlin_literal::{
    identifier_name, kotlin_char_value, kotlin_integer_value, kotlin_string_ref_name,
    kotlin_template_is_raw, kotlin_template_part_value,
};
use vlie_syntax_kind::SyntaxKind as K;

fn lex_pairs(input: &str) -> (Vec<(K, &str)>, Vec<D>) {
    let out = token_stream(input);
    let mut offset = 0usize;
    let mut pairs = Vec::with_capacity(out.tokens.len());
    for token in &out.tokens {
        let end = offset + token.len as usize;
        pairs.push((token.kind, &input[offset..end]));
        offset = end;
    }
    assert_eq!(offset, input.len(), "lossless lex failed for {input:?}");
    (pairs, out.diagnostics.into_iter().map(|d| d.kind).collect())
}

fn assert_lex(input: &str, expected: &[(K, &str)], diags: &[D]) {
    let (pairs, actual) = lex_pairs(input);
    assert_eq!(pairs, expected, "tokens for {input:?}");
    assert_eq!(actual, diags, "diagnostics for {input:?}");
}

fn assert_single(input: &str, kind: K, diags: &[D]) {
    assert_lex(input, &[(kind, input)], diags);
}

#[test]
fn hard_and_soft_keywords() {
    let hard = [
        ("as", K::KT_AS_KW),
        ("break", K::KT_BREAK_KW),
        ("class", K::KT_CLASS_KW),
        ("continue", K::KT_CONTINUE_KW),
        ("do", K::KT_DO_KW),
        ("else", K::KT_ELSE_KW),
        ("false", K::KT_FALSE_KW),
        ("for", K::KT_FOR_KW),
        ("fun", K::KT_FUN_KW),
        ("if", K::KT_IF_KW),
        ("in", K::KT_IN_KW),
        ("interface", K::KT_INTERFACE_KW),
        ("is", K::KT_IS_KW),
        ("null", K::KT_NULL_KW),
        ("object", K::KT_OBJECT_KW),
        ("package", K::KT_PACKAGE_KW),
        ("return", K::KT_RETURN_KW),
        ("super", K::KT_SUPER_KW),
        ("this", K::KT_THIS_KW),
        ("throw", K::KT_THROW_KW),
        ("true", K::KT_TRUE_KW),
        ("try", K::KT_TRY_KW),
        ("typealias", K::KT_TYPEALIAS_KW),
        ("typeof", K::KT_TYPEOF_KW),
        ("val", K::KT_VAL_KW),
        ("var", K::KT_VAR_KW),
        ("when", K::KT_WHEN_KW),
        ("while", K::KT_WHILE_KW),
    ];
    assert_eq!(hard.len(), 28);
    for (text, kind) in hard {
        assert_eq!(kotlin_keyword(text), Some(kind), "keyword: {text}");
        assert_single(text, kind, &[]);
    }

    for text in [
        "abstract",
        "actual",
        "annotation",
        "by",
        "catch",
        "companion",
        "const",
        "constructor",
        "crossinline",
        "data",
        "delegate",
        "dynamic",
        "enum",
        "expect",
        "external",
        "field",
        "file",
        "final",
        "finally",
        "get",
        "import",
        "infix",
        "init",
        "inline",
        "inner",
        "internal",
        "lateinit",
        "noinline",
        "open",
        "operator",
        "out",
        "override",
        "private",
        "protected",
        "public",
        "reified",
        "sealed",
        "set",
        "suspend",
        "tailrec",
        "value",
        "vararg",
        "where",
    ] {
        assert_eq!(kotlin_keyword(text), None, "soft keyword: {text}");
        assert_single(text, K::IDENT, &[]);
    }
    assert_eq!(kotlin_keyword("as?"), None);
    assert_eq!(kotlin_keyword(""), None);

    assert_single("as?", K::KT_AS_SAFE_KW, &[]);
    assert_lex(
        "as ?",
        &[
            (K::KT_AS_KW, "as"),
            (K::WHITESPACE, " "),
            (K::QUESTION, "?"),
        ],
        &[],
    );
    assert_lex("as?x", &[(K::KT_AS_SAFE_KW, "as?"), (K::IDENT, "x")], &[]);
    assert_lex(
        "as??",
        &[(K::KT_AS_SAFE_KW, "as?"), (K::QUESTION, "?")],
        &[],
    );
}

#[test]
fn shebang_only_at_file_start() {
    assert_lex(
        "#!/usr/bin/env kotlin\nval x",
        &[
            (K::SHEBANG, "#!/usr/bin/env kotlin"),
            (K::NEWLINE, "\n"),
            (K::KT_VAL_KW, "val"),
            (K::WHITESPACE, " "),
            (K::IDENT, "x"),
        ],
        &[],
    );
    assert_lex(
        "#!/bin/sh\r\n",
        &[(K::SHEBANG, "#!/bin/sh"), (K::NEWLINE, "\r\n")],
        &[],
    );
    assert_single("#!", K::SHEBANG, &[]);
    assert_single("#", K::HASH, &[]);
    assert_lex(
        " #!",
        &[(K::WHITESPACE, " "), (K::HASH, "#"), (K::BANG, "!")],
        &[],
    );
    assert_lex(
        "\n#!",
        &[(K::NEWLINE, "\n"), (K::HASH, "#"), (K::BANG, "!")],
        &[],
    );
}

#[test]
fn line_block_and_doc_comments() {
    assert_lex(
        "// line\nx",
        &[
            (K::LINE_COMMENT, "// line"),
            (K::NEWLINE, "\n"),
            (K::IDENT, "x"),
        ],
        &[],
    );
    assert_lex(
        "// crlf\r\n",
        &[(K::LINE_COMMENT, "// crlf"), (K::NEWLINE, "\r\n")],
        &[],
    );
    assert_single("// eof", K::LINE_COMMENT, &[]);
    assert_single("/* block */", K::BLOCK_COMMENT, &[]);
    assert_single("/** doc */", K::DOC_COMMENT, &[]);
    assert_single("/**/", K::BLOCK_COMMENT, &[]);
    assert_single("/***/", K::DOC_COMMENT, &[]);
    assert_single("/* outer /* inner */ tail */", K::BLOCK_COMMENT, &[]);
    assert_single(
        "/* /* */",
        K::BLOCK_COMMENT,
        &[D::KUnterminatedBlockComment],
    );
    assert_single(
        "/** unterminated",
        K::DOC_COMMENT,
        &[D::KUnterminatedBlockComment],
    );
    assert_single("/*", K::BLOCK_COMMENT, &[D::KUnterminatedBlockComment]);
}

#[test]
fn whitespace_newlines_and_illegal_characters() {
    assert_single(" \t\u{000C}", K::WHITESPACE, &[]);
    assert_lex(
        "\n\r\r\n",
        &[(K::NEWLINE, "\n"), (K::NEWLINE, "\r"), (K::NEWLINE, "\r\n")],
        &[],
    );
    for illegal in ["\u{000B}", "\u{0085}", "\0"] {
        assert_single(illegal, K::ERROR, &[D::KIllegalChar]);
    }
    for unexpected in ["\u{2028}", "\u{2029}", "\u{FEFF}", "€"] {
        assert_single(unexpected, K::ERROR, &[D::KUnexpectedChar]);
    }
    assert_single("٤", K::ERROR, &[D::KIllegalNonAsciiDigit]);
    assert_single("a٤", K::IDENT, &[]);
}

#[test]
fn bare_dollar_runs_and_interpolation_prefix() {
    assert_single("$", K::ERROR, &[D::KUnexpectedChar]);
    assert_lex(
        "$$$",
        &[(K::ERROR, "$"), (K::ERROR, "$"), (K::ERROR, "$")],
        &[D::KUnexpectedChar, D::KUnexpectedChar, D::KUnexpectedChar],
    );
    assert_lex(
        "$$x",
        &[(K::ERROR, "$"), (K::ERROR, "$"), (K::IDENT, "x")],
        &[D::KUnexpectedChar, D::KUnexpectedChar],
    );
    assert_lex(
        r#"$$ "a""#,
        &[
            (K::ERROR, "$"),
            (K::ERROR, "$"),
            (K::WHITESPACE, " "),
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "a"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[D::KUnexpectedChar, D::KUnexpectedChar],
    );
    assert_lex(
        r#"$"a""#,
        &[
            (K::INTERPOLATION_PREFIX, "$"),
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "a"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#"$$$"""a""""#,
        &[
            (K::INTERPOLATION_PREFIX, "$$$"),
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "a"),
            (K::STRING_TEMPLATE_END, "\"\"\""),
        ],
        &[],
    );
}

#[test]
fn kotlin_operators_and_punctuation() {
    let operators = [
        ("(", K::L_PAREN),
        (")", K::R_PAREN),
        ("[", K::L_BRACKET),
        ("]", K::R_BRACKET),
        ("{", K::L_BRACE),
        ("}", K::R_BRACE),
        (";", K::SEMICOLON),
        (";;", K::DOUBLE_SEMICOLON),
        (",", K::COMMA),
        ("~", K::TILDE),
        ("@", K::AT),
        ("#", K::HASH),
        (":", K::COLON),
        ("::", K::COLON_COLON),
        (".", K::DOT),
        ("..", K::RANGE),
        ("..<", K::RANGE_UNTIL),
        ("...", K::ELLIPSIS),
        ("+", K::PLUS),
        ("++", K::PLUS_PLUS),
        ("+=", K::PLUS_EQ),
        ("-", K::MINUS),
        ("--", K::MINUS_MINUS),
        ("-=", K::MINUS_EQ),
        ("->", K::ARROW),
        ("*", K::STAR),
        ("*=", K::STAR_EQ),
        ("/", K::SLASH),
        ("/=", K::SLASH_EQ),
        ("%", K::PERCENT),
        ("%=", K::PERCENT_EQ),
        ("=", K::EQ),
        ("==", K::EQ_EQ),
        ("===", K::EQ_EQ_EQ),
        ("=>", K::FAT_ARROW),
        ("!", K::BANG),
        ("!=", K::BANG_EQ),
        ("!==", K::BANG_EQ_EQ),
        ("!!", K::BANG_BANG),
        ("&", K::AMP),
        ("&&", K::AMP_AMP),
        ("|", K::PIPE),
        ("||", K::PIPE_PIPE),
        ("^", K::CARET),
        ("<", K::LT),
        ("<=", K::LT_EQ),
        (">", K::GT),
        (">=", K::GT_EQ),
        ("?", K::QUESTION),
        ("?.", K::SAFE_DOT),
        ("?:", K::ELVIS),
    ];
    for (text, kind) in operators {
        assert_single(text, kind, &[]);
    }
    assert_lex("?::", &[(K::QUESTION, "?"), (K::COLON_COLON, "::")], &[]);
}

#[test]
fn valid_numeric_literals_and_member_dot() {
    let groups: &[(K, &[&str])] = &[
        (
            K::INT_LITERAL,
            &[
                "0",
                "42",
                "1_000__000",
                "0xFF",
                "0X1A_2B",
                "0b1010",
                "0B11_00",
            ],
        ),
        (K::LONG_LITERAL, &["0L", "42L", "0x1L", "0b1L"]),
        (
            K::UINT_LITERAL,
            &["0u", "42U", "1_u", "1_U", "0x1u", "0b1u"],
        ),
        (
            K::ULONG_LITERAL,
            &["0uL", "42UL", "1_uL", "1_UL", "0x1UL", "0b1uL"],
        ),
        (
            K::DOUBLE_LITERAL,
            &["0.5", "1.5", ".5", ".5e+2", "1e10", "0e0"],
        ),
        (
            K::FLOAT_LITERAL,
            &["1.5f", "1.5F", ".5E-2f", "1f", "0F", "1_0.2_3e1_2F"],
        ),
    ];
    for &(kind, inputs) in groups {
        for &text in inputs {
            assert_single(text, kind, &[]);
        }
    }

    assert_lex(
        "1.toString()",
        &[
            (K::INT_LITERAL, "1"),
            (K::DOT, "."),
            (K::IDENT, "toString"),
            (K::L_PAREN, "("),
            (K::R_PAREN, ")"),
        ],
        &[],
    );
    assert_lex(
        "1..5",
        &[
            (K::INT_LITERAL, "1"),
            (K::RANGE, ".."),
            (K::INT_LITERAL, "5"),
        ],
        &[],
    );
    assert_lex(
        "1._5",
        &[(K::INT_LITERAL, "1"), (K::DOT, "."), (K::IDENT, "_5")],
        &[],
    );
}

#[test]
fn numeric_literal_diagnostics() {
    let groups: &[(K, D, &[&str])] = &[
        (
            K::INT_LITERAL,
            D::KLeadingZeroInDecimalLiteral,
            &["00", "0123", "0_1"],
        ),
        (
            K::LONG_LITERAL,
            D::KWrongLongSuffix,
            &["1l", "0x1l", "0b1l"],
        ),
        (K::ULONG_LITERAL, D::KWrongLongSuffix, &["1ul", "1_ul"]),
        (K::INT_LITERAL, D::KInvalidNumericLiteral, &["0x", "0b"]),
        (K::LONG_LITERAL, D::KInvalidNumericLiteral, &["0bL"]),
        (
            K::INT_LITERAL,
            D::KNumericUnderscoreSequence,
            &["1_", "0_", "0x_1", "0x1_", "0b_1", "0b1_"],
        ),
        (K::LONG_LITERAL, D::KNumericUnderscoreSequence, &["1_L"]),
        (K::INT_LITERAL, D::KIllegalBinaryDigit, &["0b2"]),
        (K::LONG_LITERAL, D::KIllegalBinaryDigit, &["0b109L"]),
        (K::DOUBLE_LITERAL, D::KExpectedDigit, &["1e", "1e+", "1e_"]),
        (K::FLOAT_LITERAL, D::KExpectedDigit, &["1.0E-f"]),
        (
            K::DOUBLE_LITERAL,
            D::KMalformedFpLit,
            &["1_.5", "1.5_", "1_e2", "1e_2", ".5_"],
        ),
        (K::FLOAT_LITERAL, D::KMalformedFpLit, &["1_f"]),
    ];
    for &(kind, diag, inputs) in groups {
        for &text in inputs {
            assert_single(text, kind, &[diag]);
        }
    }
    assert_lex(
        "0xG",
        &[(K::INT_LITERAL, "0x"), (K::IDENT, "G")],
        &[D::KExpectedHexDigit],
    );
}

#[test]
fn strings_templates_and_multi_dollar_interpolation() {
    assert_lex(
        r#""""#,
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#""\t\b\n\r\'\"\\\$\u0041""#,
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, r#"\t\b\n\r\'\"\\\$\u0041"#),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#""hi $name $`my var` $100 $``""#,
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "hi "),
            (K::STRING_REF, "$name"),
            (K::STRING_TEMPLATE_PART, " "),
            (K::STRING_REF, "$`my var`"),
            (K::STRING_TEMPLATE_PART, " $100 $``"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#"$$"$a $$b $$$c $${x}""#,
        &[
            (K::INTERPOLATION_PREFIX, "$$"),
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "$a "),
            (K::STRING_REF, "$$b"),
            (K::STRING_TEMPLATE_PART, " $"),
            (K::STRING_REF, "$$c"),
            (K::STRING_TEMPLATE_PART, " "),
            (K::TEMPLATE_ENTRY_START, "$${"),
            (K::IDENT, "x"),
            (K::TEMPLATE_ENTRY_END, "}"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#""${"a$b"}""#,
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::TEMPLATE_ENTRY_START, "${"),
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "a"),
            (K::STRING_REF, "$b"),
            (K::STRING_TEMPLATE_END, "\""),
            (K::TEMPLATE_ENTRY_END, "}"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
    assert_lex(
        r#""${ { a } }""#,
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::TEMPLATE_ENTRY_START, "${"),
            (K::WHITESPACE, " "),
            (K::L_BRACE, "{"),
            (K::WHITESPACE, " "),
            (K::IDENT, "a"),
            (K::WHITESPACE, " "),
            (K::R_BRACE, "}"),
            (K::WHITESPACE, " "),
            (K::TEMPLATE_ENTRY_END, "}"),
            (K::STRING_TEMPLATE_END, "\""),
        ],
        &[],
    );
}

#[test]
fn raw_multiline_strings_and_extra_quotes() {
    assert_lex(
        r#""""a\q""b""""#,
        &[
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, r#"a\q""b"#),
            (K::STRING_TEMPLATE_END, "\"\"\""),
        ],
        &[],
    );
    assert_lex(
        r#"""""a"""""#,
        &[
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "\"a\""),
            (K::STRING_TEMPLATE_END, "\"\"\""),
        ],
        &[],
    );
    let nine_quotes = "\"\"\"".repeat(3);
    assert_lex(
        &nine_quotes,
        &[
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "\"\"\""),
            (K::STRING_TEMPLATE_END, "\"\"\""),
        ],
        &[],
    );
    assert_lex(
        r#"$$"""$a $$b""""#,
        &[
            (K::INTERPOLATION_PREFIX, "$$"),
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "$a "),
            (K::STRING_REF, "$$b"),
            (K::STRING_TEMPLATE_END, "\"\"\""),
        ],
        &[],
    );
}

#[test]
fn unterminated_string_and_interpolation_contexts() {
    assert_lex(
        "\"abc\nx",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "abc"),
            (K::STRING_TEMPLATE_END, "\n"),
            (K::IDENT, "x"),
        ],
        &[D::KUnterminatedString],
    );
    assert_lex(
        "\"abc\r\n",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "abc"),
            (K::STRING_TEMPLATE_END, "\r\n"),
        ],
        &[D::KUnterminatedString],
    );
    assert_lex(
        "\"unclosed",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "unclosed"),
        ],
        &[D::KUnterminatedString],
    );
    assert_lex(
        "\"\"\"unclosed",
        &[
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "unclosed"),
        ],
        &[D::KUnterminatedMultilineString],
    );
    assert_lex(
        "\"\"\"\"",
        &[
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "\""),
        ],
        &[D::KUnterminatedMultilineString],
    );
    assert_lex(
        "\"${x",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::TEMPLATE_ENTRY_START, "${"),
            (K::IDENT, "x"),
        ],
        &[D::KUnterminatedInterpolation],
    );
    assert_lex(
        "\"${\"\"\"unclosed",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::TEMPLATE_ENTRY_START, "${"),
            (K::STRING_TEMPLATE_START, "\"\"\""),
            (K::STRING_TEMPLATE_PART, "unclosed"),
        ],
        &[D::KUnterminatedMultilineString],
    );
}

#[test]
fn string_escape_diagnostics() {
    let cases: &[(&str, &[D])] = &[
        (r#""\u""#, &[D::KInvalidUnicodeEscape]),
        (r#""\uG""#, &[D::KInvalidUnicodeEscape]),
        (r#""\u12""#, &[D::KLexerInvalidHexDigits]),
        (r#""\u12G""#, &[D::KLexerInvalidHexDigits]),
        (r#""\x41""#, &[D::KUnsupportedHexEscape]),
        (r#""\q""#, &[D::KInvalidEscape]),
        (r#""\u00411""#, &[]),
    ];
    for &(input, expected) in cases {
        assert_eq!(lex_pairs(input).1, expected, "input: {input}");
    }

    let out = token_stream(r#""\uG""#);
    assert_eq!(out.diagnostics.len(), 1);
    assert_eq!(out.diagnostics[0].range, TextRange::new(1.into(), 3.into()));

    assert_lex(
        "\"\\\n",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "\\"),
            (K::STRING_TEMPLATE_END, "\n"),
        ],
        &[D::KInvalidEscape, D::KUnterminatedString],
    );
    assert_lex(
        "\"\\",
        &[
            (K::STRING_TEMPLATE_START, "\""),
            (K::STRING_TEMPLATE_PART, "\\"),
        ],
        &[D::KUnterminatedString],
    );
}

#[test]
fn character_literals_and_diagnostics() {
    for input in [
        "'a'",
        r"'\n'",
        r"'\r'",
        r"'\t'",
        r"'\b'",
        r"'\\'",
        r"'\''",
        r#"'\"'"#,
        r"'\$'",
        r"'\u0041'",
    ] {
        assert_single(input, K::CHAR_LITERAL, &[]);
    }

    for s in ["'\r\n'", "'\n'"] {
        assert_single(s, K::CHAR_LITERAL, &[D::KIllegalLineEndInCharLit]);
    }
    for s in ["'", "'\\", "'ab'"] {
        assert_single(s, K::CHAR_LITERAL, &[D::KUnterminatedString]);
    }
    for (input, diag) in [
        ("''", D::KEmptyCharLiteral),
        (r"'\u00411'", D::KLexerInvalidUnicodeOverflow),
        (r"'\u12'", D::KLexerInvalidHexDigits),
        (r"'\u'", D::KInvalidUnicodeEscape),
        (r"'\x41'", D::KUnsupportedHexEscape),
        (r"'\q'", D::KInvalidEscape),
        ("'😀'", D::KMultipleSurrogates),
    ] {
        assert_single(input, K::CHAR_LITERAL, &[diag]);
    }
    assert_lex(
        "'\n",
        &[(K::CHAR_LITERAL, "'"), (K::NEWLINE, "\n")],
        &[D::KUnterminatedString],
    );
    assert_lex(
        "'ab\n",
        &[(K::CHAR_LITERAL, "'ab"), (K::NEWLINE, "\n")],
        &[D::KUnterminatedString],
    );
}

#[test]
fn backtick_identifiers_and_diagnostics() {
    assert_single("`foo bar`", K::IDENT, &[]);
    assert_single("`when`", K::IDENT, &[]);
    assert_single("``", K::IDENT, &[D::KEmptyBacktickIdentifier]);
    assert_lex(
        "`a\nb`c`",
        &[
            (K::ERROR, "`"),
            (K::IDENT, "a"),
            (K::NEWLINE, "\n"),
            (K::IDENT, "b"),
            (K::IDENT, "`c`"),
        ],
        &[D::KNewlineInBacktickIdentifier],
    );
    assert_lex(
        "`abc",
        &[(K::ERROR, "`"), (K::IDENT, "abc")],
        &[D::KUnterminatedBacktickIdentifier],
    );
    assert_lex(
        "`abc\n",
        &[(K::ERROR, "`"), (K::IDENT, "abc"), (K::NEWLINE, "\n")],
        &[D::KUnterminatedBacktickIdentifier],
    );
}

#[test]
fn literal_identifier_and_template_helpers() {
    for (input, expected) in [
        ("foo", "foo"),
        ("`when`", "when"),
        ("`a b`", "a b"),
        ("``", ""),
        ("`unclosed", "`unclosed"),
        ("unopened`", "unopened`"),
        ("`", "`"),
    ] {
        assert_eq!(
            identifier_name(input),
            expected,
            "identifier_name({input:?})"
        );
    }

    assert_eq!(
        kotlin_template_part_value(r#"\t\b\n\r\'\"\\\$\u0041"#, true),
        r#"\t\b\n\r\'\"\\\$\u0041"#.into()
    );
    assert_eq!(
        kotlin_template_part_value(r#"\t\b\n\r\'\"\\\$\u0041"#, false),
        "\t\u{0008}\n\r'\"\\$A".into()
    );
    for verbatim in [
        "plain text",
        "",
        r"\u",
        r"\u12",
        r"\u123G",
        r"\",
        r"abc\",
        r"\q",
        "😀",
    ] {
        assert_eq!(
            kotlin_template_part_value(verbatim, false),
            verbatim.into(),
            "{verbatim:?}"
        );
    }
    assert_eq!(
        kotlin_template_part_value(r"\u12\n", false),
        "\\u12\n".into()
    );
    assert_eq!(kotlin_template_part_value(r"😀\n", false), "😀\n".into());
    assert_eq!(
        kotlin_template_part_value(r"\uD800", false),
        JvmString::from_units(&[0xD800])
    );

    for (input, expected) in [
        (r"'\t'", 0x09),
        (r"'\b'", 0x08),
        (r"'\n'", 0x0A),
        (r"'\r'", 0x0D),
        (r"'\''", 0x27),
        (r#"'\"'"#, 0x22),
        (r"'\$'", 0x24),
        (r"'\u0041'", 0x0041),
        (r"'\uD800'", 0xD800),
        ("'z'", b'z' as u16),
        ("'ab'", b'a' as u16),
        ("'😀'", 0xD83D),
    ] {
        assert_eq!(kotlin_char_value(input), expected, "char value: {input}");
    }
    for backslash in [r"'\\'", r"'\q'", r"'\u12'", r"'\uZZZZ'", r"'\'"] {
        assert_eq!(
            kotlin_char_value(backslash),
            0x5C,
            "char value: {backslash}"
        );
    }
    for empty in ["''", "'", ""] {
        assert_eq!(kotlin_char_value(empty), 0, "char value: {empty:?}");
    }

    for zero in ["0", "0x0", "0b0"] {
        assert_eq!(kotlin_integer_value(zero), Some(0), "{zero}");
    }
    for seven in ["7u", "7U", "7l", "7L", "7uL", "7UL"] {
        assert_eq!(kotlin_integer_value(seven), Some(7), "{seven}");
    }
    for (input, expected) in [
        ("42", 42),
        ("0123", 123),
        ("0XFF_AA", 0xFFAA),
        ("0B1100_0011", 0b1100_0011),
        ("0XFFu", 0xFF),
        ("0B10UL", 2),
        ("18446744073709551615UL", u64::MAX),
    ] {
        assert_eq!(
            kotlin_integer_value(input),
            Some(expected),
            "int value: {input}"
        );
    }
    for invalid in [
        "",
        "0x",
        "0X",
        "0b",
        "0B",
        "0b2",
        "0xG",
        "uL",
        "18446744073709551616u",
    ] {
        assert_eq!(
            kotlin_integer_value(invalid),
            None,
            "invalid int: {invalid}"
        );
    }

    for raw in ["\"\"\"", "$\"\"\"", "$$\"\"\""] {
        assert!(kotlin_template_is_raw(raw), "expected raw: {raw}");
    }
    for non_raw in ["\"", "$$\"", "\"\"", ""] {
        assert!(
            !kotlin_template_is_raw(non_raw),
            "expected non-raw: {non_raw}"
        );
    }
    assert_eq!(kotlin_string_ref_name("$foo"), "foo");
    assert_eq!(kotlin_string_ref_name("$$$foo"), "foo");
    assert_eq!(kotlin_string_ref_name("$$`a b`"), "a b");
}

#[test]
#[should_panic(expected = "lexer must always advance")]
fn lex_with_panics_on_stalled_dispatch() {
    let _ = lex_with("x", |_, _| (K::IDENT, None), true);
}

#[test]
fn lex_with_recovers_on_stall_and_tracks_mode() {
    let stalled = lex_with("ab", |_, _| (K::IDENT, None), false);
    assert_eq!(stalled.tokens.len(), 2);
    assert!(
        stalled
            .tokens
            .iter()
            .all(|t| t.kind == K::ERROR && t.len == 1)
    );
    assert_eq!(
        stalled
            .diagnostics
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>(),
        vec![D::KUnexpectedChar, D::KUnexpectedChar]
    );

    let custom = lex_with("x", |_, _| (K::IDENT, Some(D::KIllegalChar)), false);
    assert_eq!(custom.tokens.len(), 1);
    assert_eq!(custom.tokens[0].kind, K::ERROR);
    assert_eq!(custom.diagnostics.len(), 1);
    assert_eq!(custom.diagnostics[0].kind, D::KIllegalChar);

    let record_modes = |input: &str| {
        let mut modes = Vec::new();
        let _ = lex_with(
            input,
            |state, cursor| {
                modes.push(state.mode());
                state.next_token(cursor)
            },
            true,
        );
        modes
    };
    assert_eq!(
        record_modes("\"a\""),
        vec![
            Mode::Normal,
            Mode::SingleLineString { dollar_count: 1 },
            Mode::SingleLineString { dollar_count: 1 },
        ]
    );
    assert_eq!(
        record_modes("$$\"\"\"a\"\"\""),
        vec![
            Mode::Normal,
            Mode::Normal,
            Mode::MultiLineString { dollar_count: 2 },
            Mode::MultiLineString { dollar_count: 2 },
        ]
    );
}
