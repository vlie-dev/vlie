// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin;

use vlie_diagnostics::DiagnosticKind;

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
