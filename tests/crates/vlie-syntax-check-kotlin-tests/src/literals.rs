// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::analysis::{ParentMap, run_checks};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_check_kotlin::all_checks;
use vlie_syntax_kind::SyntaxKind;

/// Integer verdicts recorded from the reference kotlinc, `true` for
/// `INT_LITERAL_OUT_OF_RANGE`.
#[test]
fn integer_ranges_match_kotlinc() {
    let cases = [
        ("42", false),
        ("99999999999999", false),
        ("9223372036854775807L", false),
        ("9223372036854775808", true),
        ("-9223372036854775808L", true),
        ("0xFFFFFFFF", false),
        ("0x7FFFFFFFFFFFFFFF", false),
        ("0x8000000000000000L", true),
        ("0xFFFFFFFFFFFFFFFF", true),
        ("0b10000000000000000000000000000000", false),
        ("10uL", false),
        ("4294967296u", false),
        ("18446744073709551615u", false),
        ("18446744073709551616u", true),
        ("0xFFFFFFFFFFFFFFFFu", false),
        ("0x10000000000000000uL", true),
    ];
    for (literal, overflows) in cases {
        let diags = check_kotlin(&format!("val x = {literal}"), "KIntegerOverflow");
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        let expected: &[_] = if overflows {
            &[DiagnosticKind::KIntegerOverflow]
        } else {
            &[]
        };
        assert_eq!(kinds, expected, "input: {literal}");
    }
}

#[test]
fn malformed_radix_literals_do_not_also_report_overflow() {
    for (literal, overflows) in [
        ("0x", false),
        ("0X___", false),
        ("0x1G", false),
        ("0b", false),
        ("0B___", false),
        ("0b102", false),
        ("0x7FFFFFFFFFFFFFFF", false),
        ("0x8000000000000000", true),
        ("0x8000_0000_0000_0000L", true),
        ("0b1_0001", false),
    ] {
        let source = format!("val x = {literal}");
        let diagnostics = check_kotlin(&source, "KIntegerOverflow");
        assert_eq!(diagnostics.len(), usize::from(overflows), "{literal}");
        if overflows {
            assert_eq!(
                diagnostics[0].kind,
                DiagnosticKind::KIntegerOverflow,
                "{literal}"
            );
            assert_eq!(&source[diagnostics[0].range], literal, "{literal}");
        }
    }
}

#[test]
fn recovered_hex_token_with_invalid_digit_is_not_an_overflow() {
    // The lexer normally stops at the non-hex digit. An explicitly constructed
    // recovery token exercises the validator's separate defensive contract.
    let check = all_checks()
        .iter()
        .find(|check| check.name() == "KIntegerOverflow")
        .unwrap();
    for (literal, overflows) in [
        ("0x800000000000000G", false),
        ("0x8000000000000000", true),
        ("0x7FFFFFFFFFFFFFFF", false),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(RawKind(SyntaxKind::KT_LITERAL_EXPR as u16));
        builder.token(RawKind(SyntaxKind::INT_LITERAL as u16), literal);
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diagnostics = run_checks(
            &root,
            &ParentMap::build(&root),
            FileId::new(0),
            Language::Kotlin,
            std::slice::from_ref(check),
            TargetVersions::default(),
        );
        assert_eq!(
            diagnostics.len(),
            usize::from(overflows),
            "{literal}: {diagnostics:?}"
        );
        if overflows {
            assert_eq!(
                diagnostics[0].kind,
                DiagnosticKind::KIntegerOverflow,
                "{literal}"
            );
            assert_eq!(&literal[diagnostics[0].range], literal, "{literal}");
        }
    }
}

#[test]
fn recovered_literal_ignores_nested_non_literal_tokens() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(RawKind(SyntaxKind::KT_LITERAL_EXPR as u16));
    builder.start_node(RawKind(SyntaxKind::ERROR as u16));
    builder.token(
        RawKind(SyntaxKind::INT_LITERAL as u16),
        "9223372036854775808",
    );
    builder.finish_node();
    builder.token(
        RawKind(SyntaxKind::INT_LITERAL as u16),
        "0x8000000000000000",
    );
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let check = all_checks()
        .iter()
        .find(|check| check.name() == "KIntegerOverflow")
        .unwrap();
    let diagnostics = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        std::slice::from_ref(check),
        TargetVersions::default(),
    );
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].kind, DiagnosticKind::KIntegerOverflow);
    assert_eq!(
        &root.text().to_string()[diagnostics[0].range],
        "0x8000000000000000"
    );
}

#[test]
fn every_integer_radix_agrees_at_the_signed_and_unsigned_64_bit_boundary() {
    for (radix, prefix) in [(2, "0b"), (2, "0B"), (10, ""), (16, "0x"), (16, "0X")] {
        for (maximum, suffixes) in [
            (i64::MAX as u128, &["", "L"][..]),
            (u64::MAX as u128, &["u", "U", "uL", "UL"][..]),
        ] {
            for magnitude in [maximum - 2, maximum - 1, maximum, maximum + 1, maximum + 2] {
                let digits = match radix {
                    2 => format!("{magnitude:b}"),
                    10 => magnitude.to_string(),
                    16 => format!("{magnitude:X}"),
                    _ => unreachable!(),
                };
                for separated in [false, true] {
                    let digits = if separated {
                        digits
                            .chars()
                            .map(|digit| digit.to_string())
                            .collect::<Vec<_>>()
                            .join("_")
                    } else {
                        digits.clone()
                    };
                    for suffix in suffixes {
                        let literal = format!("{prefix}{digits}{suffix}");
                        let source = format!("val x = {literal}");
                        let diagnostics = check_kotlin(&source, "KIntegerOverflow");
                        assert_eq!(
                            diagnostics.len(),
                            usize::from(magnitude > maximum),
                            "{literal}"
                        );
                        if let Some(diagnostic) = diagnostics.first() {
                            assert_eq!(
                                diagnostic.kind,
                                DiagnosticKind::KIntegerOverflow,
                                "{literal}"
                            );
                            assert_eq!(&source[diagnostic.range], literal, "{literal}");
                            assert_eq!(
                                diagnostic.reported_at(),
                                diagnostic.range.start(),
                                "{literal}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn unsigned_and_binary_and_suffix_casing_boundaries() {
    for (literal, overflows) in [
        // Exact i64::MAX and i64::MAX + 1 in decimal, hex, and binary with underscores and suffixes.
        ("9_223_372_036_854_775_807", false),
        ("9_223_372_036_854_775_807L", false),
        ("9_223_372_036_854_775_808", true),
        ("9_223_372_036_854_775_808L", true),
        ("0x7FFF_FFFF_FFFF_FFFF", false),
        ("0X7fff_ffff_ffff_ffffL", false),
        ("0x8000_0000_0000_0000", true),
        ("0X8000_0000_0000_0000L", true),
        (
            "0b01111111_11111111_11111111_11111111_11111111_11111111_11111111_11111111",
            false,
        ),
        (
            "0B10000000_00000000_00000000_00000000_00000000_00000000_00000000_00000000",
            true,
        ),
        (
            "0b10000000_00000000_00000000_00000000_00000000_00000000_00000000_00000000L",
            true,
        ),
        // Exact u64::MAX and u64::MAX + 1 across u/U/uL/UL suffixes and all radices.
        ("18446744073709551615U", false),
        ("18446744073709551615uL", false),
        ("18446744073709551615UL", false),
        ("18446744073709551616U", true),
        ("18446744073709551616uL", true),
        ("18446744073709551616UL", true),
        ("0xFFFF_FFFF_FFFF_FFFFu", false),
        ("0xFFFF_FFFF_FFFF_FFFFUL", false),
        ("0x1_0000_0000_0000_0000u", true),
        ("0x1_0000_0000_0000_0000UL", true),
        (
            "0b11111111_11111111_11111111_11111111_11111111_11111111_11111111_11111111u",
            false,
        ),
        (
            "0b1_00000000_00000000_00000000_00000000_00000000_00000000_00000000_00000000uL",
            true,
        ),
        // Malformed suffixed radix literals remain lexer errors, not overflow.
        ("0x_uL", false),
        ("0b_u", false),
        ("0xL", false),
        ("0bL", false),
    ] {
        let source = format!("val x = {literal}");
        let expected: &[&str] = if overflows { &[literal] } else { &[] };
        super::assert_ranges(&source, DiagnosticKind::KIntegerOverflow, expected);
    }
}

#[test]
fn non_integer_literals_and_subnormal_or_infinite_floats_never_trigger_integer_overflow() {
    for literal in [
        "0.0",
        "1.0f",
        "1e400",
        "1e-400",
        "1e400f",
        "1e-400F",
        "4.9e-324",
        "true",
        "false",
        "null",
        "'a'",
        "\"999999999999999999999999999\"",
    ] {
        let source = format!("val x = {literal}");
        super::assert_ranges(&source, DiagnosticKind::KIntegerOverflow, &[]);
    }
}

#[test]
fn recovered_all_four_integer_token_kinds_handle_malformed_and_overflow() {
    for (kind, text, expected) in [
        (SyntaxKind::INT_LITERAL, "9223372036854775808", true),
        (SyntaxKind::LONG_LITERAL, "9223372036854775808l", true),
        (SyntaxKind::UINT_LITERAL, "18446744073709551615u", false),
        (SyntaxKind::UINT_LITERAL, "18446744073709551616u", true),
        (SyntaxKind::ULONG_LITERAL, "18446744073709551615ul", false),
        (SyntaxKind::ULONG_LITERAL, "18446744073709551616ul", true),
        (SyntaxKind::INT_LITERAL, "0b1020", false),
        (SyntaxKind::ULONG_LITERAL, "0b___uL", false),
        (
            SyntaxKind::FLOAT_LITERAL,
            "99999999999999999999999.0",
            false,
        ),
    ] {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(RawKind(SyntaxKind::KT_LITERAL_EXPR as u16));
        builder.token(RawKind(kind as u16), text);
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let diagnostics = super::run_check_on_root(&root, "KIntegerOverflow");
        assert_eq!(
            diagnostics.len(),
            usize::from(expected),
            "{kind:?} {text}: {diagnostics:?}"
        );
    }
}

#[test]
fn integer_overflow_applies_in_kotlin_scripts() {
    super::assert_script_ranges(
        "val x = 9223372036854775808\nval y = 18446744073709551616u",
        DiagnosticKind::KIntegerOverflow,
        &["9223372036854775808", "18446744073709551616u"],
    );
}

#[test]
fn promoted_int_boundaries_zeros_and_multiple_overflows_in_one_expression() {
    // Int.MAX_VALUE + 1 and UInt.MAX_VALUE + 1 promote cleanly to Long / ULong without overflow.
    for literal in [
        "0",
        "0L",
        "0u",
        "0uL",
        "0x0",
        "0b0",
        "2147483648",
        "4294967296u",
        "-9223372036854775807",
        "-0x7FFFFFFFFFFFFFFFL",
    ] {
        let source = format!("val x = {literal}");
        super::assert_ranges(&source, DiagnosticKind::KIntegerOverflow, &[]);
    }

    // Multiple overflowing literals in one expression report each literal token range.
    super::assert_ranges(
        "val x = 9223372036854775808 + 18446744073709551616u + 0x8000000000000000L",
        DiagnosticKind::KIntegerOverflow,
        &[
            "9223372036854775808",
            "18446744073709551616u",
            "0x8000000000000000L",
        ],
    );
}
