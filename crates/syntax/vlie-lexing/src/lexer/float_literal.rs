// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value of a Java or Kotlin floating-point literal, rounded once to its
//! own type (JLS 3.10.2): `float` text is never rounded through `double`.

/// The value of a `double` literal, or `None` for malformed text.
pub fn double_literal_value(text: &str) -> Option<f64> {
    let digits = text.trim_end_matches(['d', 'D']).replace('_', "");
    match hexadecimal_body(&digits) {
        Some(body) => hexadecimal_value(body, 53, -1074),
        None => digits.parse().ok(),
    }
}

/// The value of a `float` literal, or `None` for malformed text.
pub fn float_literal_value(text: &str) -> Option<f32> {
    let digits = text.trim_end_matches(['f', 'F']).replace('_', "");
    match hexadecimal_body(&digits) {
        // The value is already rounded to `float`'s precision, so narrowing it
        // is exact, and past `Float.MAX_VALUE` it gives infinity.
        Some(body) => hexadecimal_value(body, 24, -149).map(|v| v as f32),
        None => digits.parse().ok(),
    }
}

fn hexadecimal_body(text: &str) -> Option<&str> {
    text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
}

/// The value of `1.8p3`, rounded to `precision` significant bits with no bit
/// below `2^least`, ties to even (IEEE 754 `roundTiesToEven`).
fn hexadecimal_value(body: &str, precision: i32, least: i32) -> Option<f64> {
    let (mantissa, exponent) = body.split_once(['p', 'P'])?;
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let magnitude = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    if magnitude.is_empty() || !magnitude.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // An exponent this far out is infinite or zero whatever the mantissa is.
    const FAR: i32 = 1_000_000_000;
    let mut exponent = match exponent.parse::<i64>() {
        Ok(e) => e.clamp(i64::from(-FAR), i64::from(FAR)) as i32,
        Err(_) if exponent.starts_with('-') => -FAR,
        Err(_) => FAR,
    };
    let mut significand = 0u64;
    // Set when a nonzero digit was dropped below the significand.
    let mut sticky = false;
    for (digits, is_fraction) in [(whole, false), (fraction, true)] {
        for digit in digits.chars() {
            let digit = u64::from(digit.to_digit(16)?);
            if significand >> 60 == 0 {
                significand = significand << 4 | digit;
                exponent = exponent.saturating_sub(if is_fraction { 4 } else { 0 });
            } else {
                sticky |= digit != 0;
                exponent = exponent.saturating_add(if is_fraction { 0 } else { 4 });
            }
        }
    }
    if significand == 0 {
        return Some(0.0);
    }
    let bits = 64 - significand.leading_zeros() as i32;
    let drop = (bits - precision).max(least.saturating_sub(exponent));
    if drop <= 0 {
        return Some(scale(significand, exponent));
    }
    if drop > 64 {
        return Some(0.0);
    }
    let wide = u128::from(significand);
    let kept = (wide >> drop) as u64;
    let rest = wide & ((1u128 << drop) - 1);
    let half = 1u128 << (drop - 1);
    let up = rest > half || (rest == half && (sticky || kept & 1 == 1));
    Some(scale(kept + u64::from(up), exponent + drop))
}

/// `significand * 2^exponent`. Exact for a significand of at most 53 bits and
/// an exponent no lower than the least subnormal's.
fn scale(significand: u64, exponent: i32) -> f64 {
    let mut value = significand as f64;
    let mut left = exponent;
    while left != 0 && value != 0.0 && value.is_finite() {
        let step = left.clamp(-1000, 1000);
        value *= 2f64.powi(step);
        left -= step;
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{double_literal_value, float_literal_value};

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
}
