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
