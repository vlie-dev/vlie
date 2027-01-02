// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The value of a Java or Kotlin floating-point literal, rounded once to its
//! own type (JLS 3.10.2): `float` text is never rounded through `double`.

use std::borrow::Cow;

fn without_underscores(text: &str) -> Cow<'_, str> {
    if text.as_bytes().contains(&b'_') {
        Cow::Owned(text.replace('_', ""))
    } else {
        Cow::Borrowed(text)
    }
}

/// The value of a `double` literal, or `None` for malformed text.
pub fn double_literal_value(text: &str) -> Option<f64> {
    let digits = without_underscores(text.trim_end_matches(['d', 'D']));
    match hexadecimal_body(&digits) {
        Some(body) => hexadecimal_value(body, 53, -1074),
        None => digits.parse().ok(),
    }
}

/// The value of a `float` literal, or `None` for malformed text.
pub fn float_literal_value(text: &str) -> Option<f32> {
    let digits = without_underscores(text.trim_end_matches(['f', 'F']));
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
