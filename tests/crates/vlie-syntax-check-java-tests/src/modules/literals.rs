// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextRange, TextSize};
use vlie_core::TargetVersions;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{end_of, offset_of, raw, run_check, run_check_all, run_on_root, slice};

const INT_CHECK: &str = "IntegerOverflow";
const FLOAT_CHECK: &str = "FloatRange";

fn int_overflow(source: &str) -> Vec<Diagnostic> {
    run_check(
        source,
        INT_CHECK,
        DiagnosticKind::JIntegerOverflow,
        TargetVersions::default(),
    )
}

fn float_range(source: &str) -> Vec<Diagnostic> {
    run_check_all(
        source,
        FLOAT_CHECK,
        DiagnosticKind::JFloatOverflow,
        TargetVersions::default(),
    )
}

fn synthetic_literal_root(token_kind: SyntaxKind, text: &str) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::LITERAL_EXPR));
    builder.token(raw(token_kind), text);
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}

fn synthetic_unary_literal_root(
    op_kind: SyntaxKind,
    op_text: &str,
    lit_kind: SyntaxKind,
    lit_text: &str,
) -> SyntaxNode {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::UNARY_EXPR));
    builder.token(raw(op_kind), op_text);
    builder.start_node(raw(SyntaxKind::LITERAL_EXPR));
    builder.token(raw(lit_kind), lit_text);
    builder.finish_node();
    builder.finish_node();
    SyntaxNode::new_root(builder.finish())
}

#[test]
fn binary_uppercase_prefix_and_sixty_four_bit_long_bounds() {
    let valid = [
        "0B11111111111111111111111111111111",
        "0b1111111111111111111111111111111111111111111111111111111111111111L",
        "0B1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111l",
        "0xffffffffffffffffl",
        "01777777777777777777777l",
        "0l",
    ];
    for literal in valid {
        let source = format!("class A {{ long x = {literal}; }}");
        assert!(int_overflow(&source).is_empty(), "{source}");
    }

    let overflowing = [
        "0B100000000000000000000000000000000",
        "0b10000000000000000000000000000000000000000000000000000000000000000L",
        "0B10000000000000000000000000000000000000000000000000000000000000000l",
        "0x10000000000000000l",
        "02000000000000000000000l",
    ];
    for literal in overflowing {
        let source = format!("class A {{ long x = {literal}; }}");
        let diagnostics = int_overflow(&source);
        assert_eq!(diagnostics.len(), 1, "{source}");
        assert_eq!(slice(&source, diagnostics[0].range), literal);
    }
}

#[test]
fn leading_zeros_and_negated_nondecimal_literals() {
    let valid = [
        "0x0000000000000000000000000001",
        "000000000000000000000000000001",
        "0b00000000000000000000000000000000000000000000000000000000000000000001",
        "0x0000000000000000000000000001L",
        "0000000000000000000000000000000001L",
        "-0x80000000",
        "-0xFFFFFFFF",
        "-037777777777",
        "-0x8000000000000000L",
    ];
    for expr in valid {
        let source = format!("class A {{ long x = {expr}; }}");
        assert!(int_overflow(&source).is_empty(), "{source}");
    }

    let overflowing = [
        ("-0x100000000", "0x100000000"),
        ("-040000000000", "040000000000"),
        (
            "-0b100000000000000000000000000000000",
            "0b100000000000000000000000000000000",
        ),
        ("-0x10000000000000000L", "0x10000000000000000L"),
    ];
    for (expr, token_text) in overflowing {
        let source = format!("class A {{ long x = {expr}; }}");
        let diagnostics = int_overflow(&source);
        assert_eq!(diagnostics.len(), 1, "{source}");
        assert_eq!(
            diagnostics[0].range,
            TextRange::new(offset_of(&source, token_text), end_of(&source, token_text)),
            "{source}"
        );
        assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));
    }
}

#[test]
fn synthetic_int_token_with_long_suffix_and_pos_overflow_with_bad_digit() {
    // A synthetic `INT_LITERAL` carrying an `L` suffix uses `long` bounds.
    let valid_long = synthetic_literal_root(SyntaxKind::INT_LITERAL, "9223372036854775807L");
    let diagnostics = run_on_root(
        &valid_long,
        INT_CHECK,
        DiagnosticKind::JIntegerOverflow,
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let overflow_long = synthetic_literal_root(SyntaxKind::INT_LITERAL, "9223372036854775808L");
    let diagnostics = run_on_root(
        &overflow_long,
        INT_CHECK,
        DiagnosticKind::JIntegerOverflow,
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");

    // Even under unary minus, `INT_LITERAL` only exempts `2147483648`, not `...L`.
    let negated_synthetic = synthetic_unary_literal_root(
        SyntaxKind::MINUS,
        "-",
        SyntaxKind::INT_LITERAL,
        "9223372036854775808L",
    );
    let diagnostics = run_on_root(
        &negated_synthetic,
        INT_CHECK,
        DiagnosticKind::JIntegerOverflow,
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");

    // Tokens that overflow `u64` before hitting an invalid digit belong to the lexer.
    let malformed = [
        (SyntaxKind::INT_LITERAL, "9999999999999999999999999a"),
        (SyntaxKind::INT_LITERAL, "07777777777777777777777778"),
        (SyntaxKind::INT_LITERAL, "0xffffffffffffffffffffffffz"),
        (
            SyntaxKind::INT_LITERAL,
            "0b111111111111111111111111111111111111111111111111111111111111111112",
        ),
        (SyntaxKind::LONG_LITERAL, "07777777777777777777777778L"),
    ];
    for (kind, text) in malformed {
        let root = synthetic_literal_root(kind, text);
        let diagnostics = run_on_root(
            &root,
            INT_CHECK,
            DiagnosticKind::JIntegerOverflow,
            TargetVersions::default(),
        );
        assert!(diagnostics.is_empty(), "{text}: {diagnostics:?}");
    }
}

#[test]
fn unary_minus_minimum_value_trivia_underscores_double_unary_and_detached_root() {
    let accepted = [
        "class A { int x = /* c */ - /* c */ 2147483648; }",
        "class A { long x = /* c */ - /* c */ 9223372036854775808L; }",
        "class A { long x = -9_223_372_036_854_775_808L; }",
        "class A { long x = -9_223_372_036_854_775_808l; }",
        "class A { int x = - -2147483648; }",
        "class A { long x = - -9223372036854775808L; }",
        "class A { int x = + -2147483648; }",
    ];
    for source in accepted {
        assert!(int_overflow(source).is_empty(), "{source}");
    }

    let rejected = [
        (
            "class A { long x = +9223372036854775808L; }",
            "9223372036854775808L",
        ),
        (
            "class A { long x = -(9223372036854775808L); }",
            "9223372036854775808L",
        ),
        ("class A { int x = ~2147483648; }", "2147483648"),
        (
            "class A { long x = ~9223372036854775808L; }",
            "9223372036854775808L",
        ),
        ("class A { int x = - +2147483648; }", "2147483648"),
        (
            "class A { long x = 9_223_372_036_854_775_808L; }",
            "9_223_372_036_854_775_808L",
        ),
    ];
    for (source, token_text) in rejected {
        let diagnostics = int_overflow(source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(
            diagnostics[0].range,
            TextRange::new(offset_of(source, token_text), end_of(source, token_text)),
            "{source}"
        );
        assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
        assert_eq!(diagnostics[0].checked_at(), None);
        assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));
    }

    // Detached root `LITERAL_EXPR` has no parent `UNARY_EXPR`, so minimum values fail.
    for (kind, text) in [
        (SyntaxKind::INT_LITERAL, "2147483648"),
        (SyntaxKind::LONG_LITERAL, "9223372036854775808L"),
    ] {
        let root = synthetic_literal_root(kind, text);
        let diagnostics = run_on_root(
            &root,
            INT_CHECK,
            DiagnosticKind::JIntegerOverflow,
            TargetVersions::default(),
        );
        let end = TextSize::try_from(text.len()).expect("literal length fits");
        assert_eq!(diagnostics.len(), 1, "{text}: {diagnostics:?}");
        assert_eq!(diagnostics[0].range, TextRange::new(0.into(), end));
    }
}

#[test]
fn zero_significand_and_malformed_floats_emit_no_range_diagnostics() {
    let zeros = [
        "0.0e10000",
        "0.0e10000f",
        "0.0e10000F",
        "0.0e10000d",
        "0.0e10000D",
        "0e10000",
        "0e-10000",
        ".0e-500",
        ".0e500f",
        "0x0p10000",
        "0x0.0p10000f",
        "0X0.0P10000D",
        "0x0.0p-10000",
    ];
    for literal in zeros {
        let source = format!("class A {{ double x = {literal}; }}");
        assert!(float_range(&source).is_empty(), "{source}");
    }

    for malformed in ["1e", "0x1.0", "0x.p1"] {
        let source = format!("class A {{ double x = {malformed}; }}");
        assert!(float_range(&source).is_empty(), "{source}");
        for kind in [SyntaxKind::FLOAT_LITERAL, SyntaxKind::DOUBLE_LITERAL] {
            let root = synthetic_literal_root(kind, malformed);
            let diagnostics = run_on_root(
                &root,
                FLOAT_CHECK,
                DiagnosticKind::JFloatOverflow,
                TargetVersions::default(),
            );
            assert!(
                diagnostics.is_empty(),
                "{kind:?} {malformed}: {diagnostics:?}"
            );
        }
    }
}

#[test]
fn leading_trailing_dots_underscores_uppercase_exponents_and_boundaries() {
    use DiagnosticKind::{JFloatOverflow, JFloatUnderflow};

    let accepted = [
        "1_2.3_4e2_0",
        "1.401298464324817e-45f",
        "4.9e-324",
        "0x1.fffffep127F",
        "0x1.fffffffffffffp1023",
        "0x1p-149f",
        "0x1.000001p-150f",
        "0x1p-1074",
        "0x1.00000000000001p-1075",
    ];
    for literal in accepted {
        let source = format!("class A {{ double x = {literal}; }}");
        assert!(float_range(&source).is_empty(), "{source}");
    }

    let rejected = [
        (".1e-500", JFloatUnderflow),
        ("1.e500", JFloatOverflow),
        (".1e-50f", JFloatUnderflow),
        (".1e50f", JFloatOverflow),
        ("1.e-46f", JFloatUnderflow),
        ("3_4.0e38f", JFloatOverflow),
        ("0x1_0p1024", JFloatOverflow),
        ("0x1_0p-1080", JFloatUnderflow),
        ("1_0.5e-47f", JFloatUnderflow),
        ("1E309", JFloatOverflow),
        ("1E39F", JFloatOverflow),
        ("0X1P1024", JFloatOverflow),
        ("0X1P128F", JFloatOverflow),
        ("1E-325", JFloatUnderflow),
        ("1E-46F", JFloatUnderflow),
        ("0X1P-1075", JFloatUnderflow),
        ("0X1P-150F", JFloatUnderflow),
        ("7.006492321624085e-46f", JFloatUnderflow),
        ("2.4e-324", JFloatUnderflow),
    ];
    for (literal, expected) in rejected {
        let source = format!("class A {{ double x = {literal}; }}");
        let diagnostics = float_range(&source);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        assert_eq!(diagnostics[0].kind, expected, "{source}");
        assert_eq!(
            diagnostics[0].range,
            TextRange::new(offset_of(&source, literal), end_of(&source, literal)),
            "{source}"
        );
        assert_eq!(diagnostics[0].reported_at(), diagnostics[0].range.start());
        assert_eq!(diagnostics[0].checked_at(), None);
        assert_eq!(diagnostics[0].javac_stage(), Some(JavacStage::Parser));
    }
}

#[test]
fn non_matching_and_cross_kind_literal_tokens_are_ignored() {
    let source = concat!(
        "class A { ",
        "String s = \"999999999999999999999999\"; ",
        "char c = '9'; ",
        "boolean t = true; ",
        "boolean f = false; ",
        "Object n = null; ",
        "double d = 1e500; ",
        "int i = 2147483648; ",
        "}"
    );

    // `IntegerOverflow` ignores strings, chars, booleans, null, and floats.
    let int_diags = int_overflow(source);
    assert_eq!(int_diags.len(), 1, "{int_diags:?}");
    assert_eq!(slice(source, int_diags[0].range), "2147483648");

    // `FloatRange` ignores strings, chars, booleans, null, and integers.
    let float_diags = float_range(source);
    assert_eq!(float_diags.len(), 1, "{float_diags:?}");
    assert_eq!(float_diags[0].kind, DiagnosticKind::JFloatOverflow);
    assert_eq!(slice(source, float_diags[0].range), "1e500");
}
