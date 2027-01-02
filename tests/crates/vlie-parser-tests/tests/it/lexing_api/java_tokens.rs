// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for the Java lexer (`lexer/java/{mod,number,operator,string}.rs`).

use rowan::{TextRange, TextSize};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lexing::lexer::java::{java_keyword, lex_with, lexer_faults, token_stream};
use vlie_syntax_kind::SyntaxKind;

fn kinds_and_texts(input: &str) -> Vec<(SyntaxKind, &str)> {
    let out = token_stream(input);
    let mut offset = 0usize;
    let mut res = Vec::with_capacity(out.tokens.len());
    for tok in &out.tokens {
        let end = offset + tok.len as usize;
        res.push((tok.kind, &input[offset..end]));
        offset = end;
    }
    assert_eq!(offset, input.len(), "lossless invariant for {input:?}");
    res
}

fn diag_kinds(input: &str) -> Vec<DiagnosticKind> {
    token_stream(input)
        .diagnostics
        .into_iter()
        .map(|d| d.kind)
        .collect()
}

#[test]
fn java_lexer_faults_classifies_all_24_diagnostic_kinds() {
    let operand_preserving = [
        DiagnosticKind::JIllegalNonAsciiDigit,
        DiagnosticKind::JInvalidNumericLiteral,
        DiagnosticKind::JExpectedHexDigit,
        DiagnosticKind::JExpectedDigit,
        DiagnosticKind::JNumericUnderscoreSequence,
        DiagnosticKind::JIllegalBinaryDigit,
        DiagnosticKind::JIllegalOctalDigit,
        DiagnosticKind::JMalformedFpLit,
        DiagnosticKind::JHexFloatWithoutExponent,
        DiagnosticKind::JInvalidUnicodeEscape,
        DiagnosticKind::JLexerInvalidHexDigits,
    ];
    let token_losing = [
        DiagnosticKind::JEmptyCharLiteral,
        DiagnosticKind::JIllegalChar,
        DiagnosticKind::JIllegalDot,
        DiagnosticKind::JIllegalLineContinuation,
        DiagnosticKind::JIllegalLineEndInCharLit,
        DiagnosticKind::JIllegalTextBlockOpen,
        DiagnosticKind::JInvalidEscape,
        DiagnosticKind::JMultipleSurrogates,
        DiagnosticKind::JUnexpectedChar,
        DiagnosticKind::JUnsupportedHexEscape,
        DiagnosticKind::JUnterminatedBlockComment,
        DiagnosticKind::JUnterminatedString,
        DiagnosticKind::JUnterminatedTextBlock,
    ];
    let mut diags = Vec::new();
    for (i, &kind) in operand_preserving
        .iter()
        .chain(token_losing.iter())
        .enumerate()
    {
        let start = TextSize::from((i * 4) as u32);
        diags.push(Diagnostic::new(kind, TextRange::at(start, 2.into())));
    }
    let faults = lexer_faults(&diags);
    assert_eq!(faults.len(), operand_preserving.len() + token_losing.len());
    for (i, fault) in faults.iter().enumerate() {
        assert_eq!(fault.offset, (i * 4) as u32);
        assert_eq!(
            fault.token_lost,
            i >= operand_preserving.len(),
            "kind: {:?}",
            diags[i].kind
        );
    }
}

#[test]
fn java_whitespace_newlines_bom_ctrl_z_and_control_chars() {
    assert_eq!(
        kinds_and_texts("\u{FEFF} \t\u{000C}\n\r\r\n\r\r\u{001A}"),
        vec![
            (SyntaxKind::BOM, "\u{FEFF}"),
            (SyntaxKind::WHITESPACE, " \t\u{000C}"),
            (SyntaxKind::NEWLINE, "\n"),
            (SyntaxKind::NEWLINE, "\r"),
            (SyntaxKind::NEWLINE, "\r\n"),
            (SyntaxKind::NEWLINE, "\r"),
            (SyntaxKind::NEWLINE, "\r"),
            (SyntaxKind::WHITESPACE, "\u{001A}"),
        ]
    );
    assert!(diag_kinds("\u{FEFF} \t\u{000C}\n\r\r\n\u{001A}").is_empty());

    // Ctrl-Z in the middle of a file is an illegal control character.
    assert_eq!(
        kinds_and_texts("\u{001A}x"),
        vec![(SyntaxKind::ERROR, "\u{001A}"), (SyntaxKind::IDENT, "x")]
    );
    assert_eq!(diag_kinds("\u{001A}x"), vec![DiagnosticKind::JIllegalChar]);

    // Illegal control chars outside identifiers vs ignorable control chars inside identifiers.
    for ctrl in [
        '\0', '\u{0001}', '\u{0008}', '\u{000B}', '\u{000E}', '\u{001F}', '\u{007F}',
    ] {
        let s = ctrl.to_string();
        assert_eq!(
            diag_kinds(&s),
            vec![DiagnosticKind::JIllegalChar],
            "ctrl U+{:04X}",
            ctrl as u32
        );
        assert_eq!(kinds_and_texts(&s)[0].0, SyntaxKind::ERROR);
    }
    assert_eq!(kinds_and_texts("a\0b"), vec![(SyntaxKind::IDENT, "a\0b")]);
    assert!(diag_kinds("a\0b").is_empty());

    // Unexpected non-identifier characters (note `€` is Unicode Sc, a valid Java ident start).
    assert_eq!(kinds_and_texts("€"), vec![(SyntaxKind::IDENT, "€")]);
    for ch in ["#", "`", "©"] {
        assert_eq!(kinds_and_texts(ch), vec![(SyntaxKind::ERROR, ch)]);
        assert_eq!(diag_kinds(ch), vec![DiagnosticKind::JUnexpectedChar]);
    }
}

#[test]
fn java_comments_do_not_nest_and_handle_empty_doc_and_eof() {
    assert_eq!(
        kinds_and_texts("// line\n/* block */ /** doc */ /**/"),
        vec![
            (SyntaxKind::LINE_COMMENT, "// line"),
            (SyntaxKind::NEWLINE, "\n"),
            (SyntaxKind::BLOCK_COMMENT, "/* block */"),
            (SyntaxKind::WHITESPACE, " "),
            (SyntaxKind::DOC_COMMENT, "/** doc */"),
            (SyntaxKind::WHITESPACE, " "),
            (SyntaxKind::DOC_COMMENT, "/**/"),
        ]
    );
    // Java block comments do NOT nest: first */ closes the comment.
    assert_eq!(
        kinds_and_texts("/* a /* b */ c */"),
        vec![
            (SyntaxKind::BLOCK_COMMENT, "/* a /* b */"),
            (SyntaxKind::WHITESPACE, " "),
            (SyntaxKind::IDENT, "c"),
            (SyntaxKind::WHITESPACE, " "),
            (SyntaxKind::STAR, "*"),
            (SyntaxKind::SLASH, "/"),
        ]
    );
    // Unterminated block and doc comments.
    for src in ["/* open", "/** open"] {
        let out = token_stream(src);
        assert_eq!(out.tokens.len(), 1);
        assert_eq!(
            out.diagnostics.iter().map(|d| d.kind).collect::<Vec<_>>(),
            vec![DiagnosticKind::JUnterminatedBlockComment]
        );
    }
}

#[test]
fn java_keywords_contextual_identifiers_and_unicode_keywords() {
    let all_keywords = [
        ("abstract", SyntaxKind::ABSTRACT_KW),
        ("assert", SyntaxKind::ASSERT_KW),
        ("boolean", SyntaxKind::BOOLEAN_KW),
        ("break", SyntaxKind::BREAK_KW),
        ("byte", SyntaxKind::BYTE_KW),
        ("case", SyntaxKind::CASE_KW),
        ("catch", SyntaxKind::CATCH_KW),
        ("char", SyntaxKind::CHAR_KW),
        ("class", SyntaxKind::CLASS_KW),
        ("const", SyntaxKind::CONST_KW),
        ("continue", SyntaxKind::CONTINUE_KW),
        ("default", SyntaxKind::DEFAULT_KW),
        ("do", SyntaxKind::DO_KW),
        ("double", SyntaxKind::DOUBLE_KW),
        ("else", SyntaxKind::ELSE_KW),
        ("enum", SyntaxKind::ENUM_KW),
        ("extends", SyntaxKind::EXTENDS_KW),
        ("final", SyntaxKind::FINAL_KW),
        ("finally", SyntaxKind::FINALLY_KW),
        ("float", SyntaxKind::FLOAT_KW),
        ("for", SyntaxKind::FOR_KW),
        ("goto", SyntaxKind::GOTO_KW),
        ("if", SyntaxKind::IF_KW),
        ("implements", SyntaxKind::IMPLEMENTS_KW),
        ("import", SyntaxKind::IMPORT_KW),
        ("instanceof", SyntaxKind::INSTANCEOF_KW),
        ("int", SyntaxKind::INT_KW),
        ("interface", SyntaxKind::INTERFACE_KW),
        ("long", SyntaxKind::LONG_KW),
        ("native", SyntaxKind::NATIVE_KW),
        ("new", SyntaxKind::NEW_KW),
        ("package", SyntaxKind::PACKAGE_KW),
        ("private", SyntaxKind::PRIVATE_KW),
        ("protected", SyntaxKind::PROTECTED_KW),
        ("public", SyntaxKind::PUBLIC_KW),
        ("return", SyntaxKind::RETURN_KW),
        ("short", SyntaxKind::SHORT_KW),
        ("static", SyntaxKind::STATIC_KW),
        ("strictfp", SyntaxKind::STRICTFP_KW),
        ("super", SyntaxKind::SUPER_KW),
        ("switch", SyntaxKind::SWITCH_KW),
        ("synchronized", SyntaxKind::SYNCHRONIZED_KW),
        ("this", SyntaxKind::THIS_KW),
        ("throw", SyntaxKind::THROW_KW),
        ("throws", SyntaxKind::THROWS_KW),
        ("transient", SyntaxKind::TRANSIENT_KW),
        ("try", SyntaxKind::TRY_KW),
        ("void", SyntaxKind::VOID_KW),
        ("volatile", SyntaxKind::VOLATILE_KW),
        ("while", SyntaxKind::WHILE_KW),
        ("true", SyntaxKind::BOOL_LITERAL),
        ("false", SyntaxKind::BOOL_LITERAL),
        ("null", SyntaxKind::NULL_LITERAL),
    ];
    for (text, expected) in all_keywords {
        assert_eq!(java_keyword(text), Some(expected), "keyword: {text}");
        assert_eq!(kinds_and_texts(text), vec![(expected, text)], "lex: {text}");
    }
    for non_kw in [
        "var", "record", "sealed", "permits", "yield", "when", "module", "open", "_", "Class",
    ] {
        assert_eq!(java_keyword(non_kw), None, "non-keyword: {non_kw}");
        assert_eq!(kinds_and_texts(non_kw), vec![(SyntaxKind::IDENT, non_kw)]);
    }

    // Decoded \u0070ublic becomes PUBLIC_KW with original 11-byte length.
    assert_eq!(
        kinds_and_texts("\\u0070ublic"),
        vec![(SyntaxKind::PUBLIC_KW, "\\u0070ublic")]
    );
}

#[test]
fn java_operators_and_dots() {
    let ops = [
        ("(", SyntaxKind::L_PAREN),
        (")", SyntaxKind::R_PAREN),
        ("[", SyntaxKind::L_BRACKET),
        ("]", SyntaxKind::R_BRACKET),
        ("{", SyntaxKind::L_BRACE),
        ("}", SyntaxKind::R_BRACE),
        (",", SyntaxKind::COMMA),
        (";", SyntaxKind::SEMICOLON),
        ("@", SyntaxKind::AT),
        ("?", SyntaxKind::QUESTION),
        ("~", SyntaxKind::TILDE),
        (".", SyntaxKind::DOT),
        ("...", SyntaxKind::ELLIPSIS),
        (":", SyntaxKind::COLON),
        ("::", SyntaxKind::COLON_COLON),
        ("+", SyntaxKind::PLUS),
        ("++", SyntaxKind::PLUS_PLUS),
        ("+=", SyntaxKind::PLUS_EQ),
        ("-", SyntaxKind::MINUS),
        ("--", SyntaxKind::MINUS_MINUS),
        ("-=", SyntaxKind::MINUS_EQ),
        ("->", SyntaxKind::ARROW),
        ("*", SyntaxKind::STAR),
        ("*=", SyntaxKind::STAR_EQ),
        ("/", SyntaxKind::SLASH),
        ("/=", SyntaxKind::SLASH_EQ),
        ("%", SyntaxKind::PERCENT),
        ("%=", SyntaxKind::PERCENT_EQ),
        ("&", SyntaxKind::AMP),
        ("&&", SyntaxKind::AMP_AMP),
        ("&=", SyntaxKind::AMP_EQ),
        ("|", SyntaxKind::PIPE),
        ("||", SyntaxKind::PIPE_PIPE),
        ("|=", SyntaxKind::PIPE_EQ),
        ("^", SyntaxKind::CARET),
        ("^=", SyntaxKind::CARET_EQ),
        ("!", SyntaxKind::BANG),
        ("!=", SyntaxKind::BANG_EQ),
        ("=", SyntaxKind::EQ),
        ("==", SyntaxKind::EQ_EQ),
        ("<", SyntaxKind::LT),
        ("<=", SyntaxKind::LT_EQ),
        ("<<", SyntaxKind::LT_LT),
        ("<<=", SyntaxKind::LT_LT_EQ),
        (">", SyntaxKind::GT),
        (">=", SyntaxKind::GT_EQ),
        (">>", SyntaxKind::GT_GT),
        (">>=", SyntaxKind::GT_GT_EQ),
        (">>>", SyntaxKind::GT_GT_GT),
        (">>>=", SyntaxKind::GT_GT_GT_EQ),
    ];
    for (src, kind) in ops {
        assert_eq!(kinds_and_texts(src), vec![(kind, src)], "op: {src}");
        assert!(diag_kinds(src).is_empty(), "op diag: {src}");
    }
    assert_eq!(kinds_and_texts(".."), vec![(SyntaxKind::ERROR, "..")]);
    assert_eq!(diag_kinds(".."), vec![DiagnosticKind::JIllegalDot]);
}

#[test]
fn java_numeric_literals_and_diagnostics() {
    // Valid numbers across all radices and float shapes.
    let valid = [
        ("0", SyntaxKind::INT_LITERAL),
        ("42", SyntaxKind::INT_LITERAL),
        ("1_000_000L", SyntaxKind::LONG_LITERAL),
        ("1__2l", SyntaxKind::LONG_LITERAL),
        ("077", SyntaxKind::INT_LITERAL),
        ("0_7_7L", SyntaxKind::LONG_LITERAL),
        ("08.5", SyntaxKind::DOUBLE_LITERAL),
        ("090f", SyntaxKind::FLOAT_LITERAL),
        ("09e1", SyntaxKind::DOUBLE_LITERAL),
        ("08d", SyntaxKind::DOUBLE_LITERAL),
        ("1.", SyntaxKind::DOUBLE_LITERAL),
        ("1.5", SyntaxKind::DOUBLE_LITERAL),
        (".5", SyntaxKind::DOUBLE_LITERAL),
        ("1e5", SyntaxKind::DOUBLE_LITERAL),
        ("1E+5", SyntaxKind::DOUBLE_LITERAL),
        ("1e-5", SyntaxKind::DOUBLE_LITERAL),
        ("1.5f", SyntaxKind::FLOAT_LITERAL),
        ("1.5F", SyntaxKind::FLOAT_LITERAL),
        ("1.5d", SyntaxKind::DOUBLE_LITERAL),
        ("1.5D", SyntaxKind::DOUBLE_LITERAL),
        ("1.e5", SyntaxKind::DOUBLE_LITERAL),
        ("1.f", SyntaxKind::FLOAT_LITERAL),
        ("1.d", SyntaxKind::DOUBLE_LITERAL),
        ("0x0", SyntaxKind::INT_LITERAL),
        ("0XDEAD_BEEFl", SyntaxKind::LONG_LITERAL),
        ("0x1p0", SyntaxKind::DOUBLE_LITERAL),
        ("0X1.8P-3f", SyntaxKind::FLOAT_LITERAL),
        ("0x.8p0d", SyntaxKind::DOUBLE_LITERAL),
        ("0x1.p0", SyntaxKind::DOUBLE_LITERAL),
        ("0b0", SyntaxKind::INT_LITERAL),
        ("0B1010_0101L", SyntaxKind::LONG_LITERAL),
    ];
    for (src, kind) in valid {
        assert_eq!(kinds_and_texts(src), vec![(kind, src)], "valid num: {src}");
        assert!(diag_kinds(src).is_empty(), "valid num diag: {src}");
    }

    // No 0o octal prefix in Java; dot before identifier stays DOT.
    assert_eq!(
        kinds_and_texts("0o17"),
        vec![(SyntaxKind::INT_LITERAL, "0"), (SyntaxKind::IDENT, "o17")]
    );
    assert_eq!(
        kinds_and_texts("1.toString"),
        vec![
            (SyntaxKind::INT_LITERAL, "1"),
            (SyntaxKind::DOT, "."),
            (SyntaxKind::IDENT, "toString"),
        ]
    );

    // Every Java numeric diagnostic.
    let invalid = [
        ("08", DiagnosticKind::JIllegalOctalDigit),
        ("018L", DiagnosticKind::JIllegalOctalDigit),
        ("1._5", DiagnosticKind::JNumericUnderscoreSequence),
        ("1_.5", DiagnosticKind::JNumericUnderscoreSequence),
        ("1.5_", DiagnosticKind::JNumericUnderscoreSequence),
        ("1e", DiagnosticKind::JExpectedDigit),
        ("1e+", DiagnosticKind::JExpectedDigit),
        ("1e-", DiagnosticKind::JExpectedDigit),
        ("1e_5", DiagnosticKind::JNumericUnderscoreSequence),
        ("1e5_", DiagnosticKind::JNumericUnderscoreSequence),
        ("0x", DiagnosticKind::JInvalidNumericLiteral),
        ("0x ", DiagnosticKind::JInvalidNumericLiteral),
        ("0xG", DiagnosticKind::JExpectedHexDigit),
        ("0x_1", DiagnosticKind::JNumericUnderscoreSequence),
        ("0x_", DiagnosticKind::JInvalidNumericLiteral),
        ("0x.p1", DiagnosticKind::JInvalidNumericLiteral),
        ("0x1.5", DiagnosticKind::JHexFloatWithoutExponent),
        ("0x1.5p", DiagnosticKind::JExpectedDigit),
        ("0x1p", DiagnosticKind::JExpectedDigit),
        ("0b", DiagnosticKind::JInvalidNumericLiteral),
        ("0b2", DiagnosticKind::JIllegalBinaryDigit),
        ("0b102", DiagnosticKind::JIllegalBinaryDigit),
        ("0b_1", DiagnosticKind::JNumericUnderscoreSequence),
        ("0b1_", DiagnosticKind::JNumericUnderscoreSequence),
        ("1٤", DiagnosticKind::JIllegalNonAsciiDigit),
        ("0xＡ", DiagnosticKind::JIllegalNonAsciiDigit),
    ];
    for (src, expected) in invalid {
        let diags = diag_kinds(src);
        assert_eq!(diags, vec![expected], "invalid num: {src}");
    }

    // Priority: shape error beats non-ASCII digit, which beats underscore.
    assert_eq!(
        diag_kinds("0x_٤"),
        vec![DiagnosticKind::JIllegalNonAsciiDigit]
    );
    assert_eq!(
        diag_kinds("0b2_٤"),
        vec![DiagnosticKind::JIllegalBinaryDigit]
    );

    // JMalformedFpLit carries reported_at == range.end().
    let fp = token_stream("1.2.3");
    assert_eq!(fp.diagnostics.len(), 1);
    assert_eq!(fp.diagnostics[0].kind, DiagnosticKind::JMalformedFpLit);
    assert_eq!(
        fp.diagnostics[0].reported_at(),
        fp.diagnostics[0].range.end()
    );
}

#[test]
fn java_chars_strings_text_blocks_and_crlf_char_regression() {
    // Valid chars, strings, text blocks.
    for (src, kind) in [
        ("'a'", SyntaxKind::CHAR_LITERAL),
        (r"'\n'", SyntaxKind::CHAR_LITERAL),
        (r"'\s'", SyntaxKind::CHAR_LITERAL),
        (r"'\0'", SyntaxKind::CHAR_LITERAL),
        (r"'\377'", SyntaxKind::CHAR_LITERAL),
        (r"'\u0041'", SyntaxKind::CHAR_LITERAL),
        (r"'\uD800'", SyntaxKind::CHAR_LITERAL),
        (r#""""#, SyntaxKind::STRING_LITERAL),
        (
            r#""\b\t\n\f\r\"\'\\\s\0\400\08""#,
            SyntaxKind::STRING_LITERAL,
        ),
        (
            "\"\"\"  \t\u{000C}\nhello \"\" \\\"\"\" \\\nworld\n\"\"\"",
            SyntaxKind::TEXT_BLOCK,
        ),
    ] {
        assert_eq!(
            kinds_and_texts(src),
            vec![(kind, src)],
            "valid lit: {src:?}"
        );
        assert!(diag_kinds(src).is_empty(), "valid lit diag: {src:?}");
    }

    // Regression: `'\r\n'` reports ONE JIllegalLineEndInCharLit (matching javac 27),
    // consuming the CRLF and closing quote as one CHAR_LITERAL token.
    let crlf_char = "'\r\n'";
    assert_eq!(
        kinds_and_texts(crlf_char),
        vec![(SyntaxKind::CHAR_LITERAL, crlf_char)]
    );
    assert_eq!(
        diag_kinds(crlf_char),
        vec![DiagnosticKind::JIllegalLineEndInCharLit]
    );

    // Unclosed `'\r\n` also consumes the CRLF cleanly with one diagnostic.
    let crlf_unclosed = "'\r\n";
    assert_eq!(
        kinds_and_texts(crlf_unclosed),
        vec![(SyntaxKind::CHAR_LITERAL, crlf_unclosed)]
    );
    assert_eq!(
        diag_kinds(crlf_unclosed),
        vec![DiagnosticKind::JIllegalLineEndInCharLit]
    );

    // Char literal diagnostics.
    assert_eq!(diag_kinds("''"), vec![DiagnosticKind::JEmptyCharLiteral]);
    assert_eq!(diag_kinds("'"), vec![DiagnosticKind::JUnterminatedString]);
    assert_eq!(
        diag_kinds("'\n'"),
        vec![DiagnosticKind::JIllegalLineEndInCharLit]
    );
    assert_eq!(
        diag_kinds("'\r'"),
        vec![DiagnosticKind::JIllegalLineEndInCharLit]
    );
    assert_eq!(
        diag_kinds("'😀'"),
        vec![DiagnosticKind::JMultipleSurrogates]
    );
    assert_eq!(
        diag_kinds(r"'\x41'"),
        vec![DiagnosticKind::JUnsupportedHexEscape]
    );
    assert_eq!(diag_kinds(r"'\q'"), vec![DiagnosticKind::JInvalidEscape]);
    // After an already-reported invalid escape, remaining chars up to closing `'` stay in the char literal.
    assert_eq!(
        kinds_and_texts(r"'\qabc'"),
        vec![(SyntaxKind::CHAR_LITERAL, r"'\qabc'")]
    );
    assert_eq!(diag_kinds(r"'\qabc'"), vec![DiagnosticKind::JInvalidEscape]);
    // `'ab'` ends after `'a` and lexes `b` and `'` anew.
    assert_eq!(
        kinds_and_texts("'ab'"),
        vec![
            (SyntaxKind::CHAR_LITERAL, "'a"),
            (SyntaxKind::IDENT, "b"),
            (SyntaxKind::CHAR_LITERAL, "'"),
        ]
    );

    // String literal diagnostics.
    assert_eq!(
        diag_kinds("\"unterminated"),
        vec![DiagnosticKind::JUnterminatedString]
    );
    assert_eq!(
        kinds_and_texts("\"open\nx"),
        vec![
            (SyntaxKind::STRING_LITERAL, "\"open"),
            (SyntaxKind::NEWLINE, "\n"),
            (SyntaxKind::IDENT, "x"),
        ]
    );
    assert_eq!(
        diag_kinds("\"\\\n"),
        vec![DiagnosticKind::JIllegalLineContinuation]
    );
    assert_eq!(
        diag_kinds("\"\\\n\""),
        vec![
            DiagnosticKind::JIllegalLineContinuation,
            DiagnosticKind::JUnterminatedString,
        ]
    );
    assert_eq!(
        diag_kinds(r#""\x41""#),
        vec![DiagnosticKind::JUnsupportedHexEscape]
    );
    assert_eq!(diag_kinds(r#""\q""#), vec![DiagnosticKind::JInvalidEscape]);

    // Text block diagnostics and `reported_at == range.end()` on JIllegalTextBlockOpen.
    let bad_open = token_stream("\"\"\"abc\n");
    assert_eq!(bad_open.diagnostics.len(), 1);
    assert_eq!(
        bad_open.diagnostics[0].kind,
        DiagnosticKind::JIllegalTextBlockOpen
    );
    assert_eq!(
        bad_open.diagnostics[0].reported_at(),
        bad_open.diagnostics[0].range.end()
    );
    assert_eq!(
        diag_kinds("\"\"\"\nunclosed"),
        vec![DiagnosticKind::JUnterminatedTextBlock]
    );
    // Repeated unclosed text blocks (with a content line so the first rewinds before the second)
    // trigger the `has_unclosed_text_block` fast-path guard.
    let repeated_unclosed = diag_kinds("\\\"\"\"\ncontent\n\\\"\"\"\n");
    assert_eq!(
        repeated_unclosed
            .iter()
            .filter(|&&k| k == DiagnosticKind::JUnterminatedTextBlock)
            .count(),
        2
    );

    // Malformed \u suppression: stray `\` inside `\u12` reports ONLY JLexerInvalidHexDigits,
    // while an unclosed string containing `\u12` reports both its own error and the escape error.
    assert_eq!(
        diag_kinds("\\u12"),
        vec![DiagnosticKind::JLexerInvalidHexDigits]
    );
    assert_eq!(
        diag_kinds("\\uZ"),
        vec![DiagnosticKind::JInvalidUnicodeEscape]
    );
    assert_eq!(
        diag_kinds("\"\\u12"),
        vec![
            DiagnosticKind::JUnterminatedString,
            DiagnosticKind::JLexerInvalidHexDigits,
        ]
    );
}

#[test]
#[should_panic(expected = "lexer must always advance")]
fn java_lex_with_assert_advance_panics_on_stalled_dispatch() {
    let _ = lex_with("a", |_| (SyntaxKind::ERROR, None), true);
}
