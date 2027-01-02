// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lexing::lexer::float_literal::{double_literal_value, float_literal_value};

/// Values from JLS 3.10.2 and `Double`/`Float` constants.
#[test]
fn hexadecimal_literals_round_once_to_their_type() {
    let doubles = [
        ("0x1.8p1", 3.0),
        ("0x.8p0", 0.5),
        ("0X1P-1074d", f64::from_bits(1)),
        ("0x1.fffffffffffffp1023", f64::MAX),
        ("0x1.0000000000000_8p0", 1.0),
        (
            "0x1.00000000000008001p0",
            f64::from_bits(0x3FF0_0000_0000_0001),
        ),
        ("0x1p1024", f64::INFINITY),
        ("0x1p-1076", 0.0),
        ("0x0p99999999999", 0.0),
    ];
    for (text, value) in doubles {
        assert_eq!(double_literal_value(text), Some(value), "input: {text}");
    }
    let floats = [
        ("0x1.fffffeP+127f", f32::MAX),
        ("0x1p-149f", f32::from_bits(1)),
        ("0x1.000001p0f", 1.0),
        ("0x1.0000010000001p0f", f32::from_bits(0x3F80_0001)),
        ("0x1p128f", f32::INFINITY),
    ];
    for (text, value) in floats {
        assert_eq!(float_literal_value(text), Some(value), "input: {text}");
    }
}

/// A literal the lexer reports as malformed has no value.
#[test]
fn a_hexadecimal_literal_without_exponent_digits_has_no_value() {
    for text in ["0x1p", "0x1p+", "0x1.5p-", "0x1p1.5", "0x1px"] {
        assert_eq!(double_literal_value(text), None, "input: {text}");
    }
}

#[test]
fn decimal_float_text_is_not_rounded_through_double() {
    // Through `double` this halfway case rounds down to 1.0f.
    assert_eq!(
        float_literal_value("1.00000005960464477540f"),
        Some(f32::from_bits(0x3F80_0001))
    );
    assert_eq!(double_literal_value("1_0.5"), Some(10.5));
    assert_eq!(double_literal_value("0x.p1"), None);
}

#[test]
fn shared_float_decoders_do_not_translate_java_unicode_escapes() {
    // Kotlin does not apply Java JLS 3.3 `\uXXXX` translation to numeric literals (SPC-0410),
    // so the shared float/double literal decoders stay language-agnostic.
    assert_eq!(float_literal_value(r"\u0031.5f"), None);
    assert_eq!(double_literal_value(r"\u0031.5"), None);
    assert_eq!(double_literal_value(r"0x\u0031.8p1"), None);
}
