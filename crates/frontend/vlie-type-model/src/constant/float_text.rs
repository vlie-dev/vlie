// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text Java writes a floating-point value as.

/// `Double.toString` or `Float.toString`: the shortest decimal that reads
/// back as the value, never fewer than two significant digits before
/// trailing zeros are dropped, written plainly for a magnitude from 10^-3
/// up to 10^7 and as `d.dddEn` otherwise.
pub(super) fn java_float_text(value: f64, is_float: bool) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0"
        } else {
            "0.0"
        }
        .to_string();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let magnitude = value.abs();
    let scientific = |two_digits: bool| match (is_float, two_digits) {
        (true, false) => format!("{:e}", magnitude as f32),
        (true, true) => format!("{:.1e}", magnitude as f32),
        (false, false) => format!("{magnitude:e}"),
        (false, true) => format!("{magnitude:.1e}"),
    };
    let split = |text: &str| {
        let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
        let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
        (digits, exponent.parse::<i32>().unwrap_or(0))
    };
    let (mut digits, mut exponent) = split(&scientific(false));
    if digits.len() == 1 {
        (digits, exponent) = split(&scientific(true));
    }
    let digits = {
        let trimmed = digits.trim_end_matches('0');
        if trimmed.is_empty() { "0" } else { trimmed }.to_string()
    };
    let body = if (-3..7).contains(&exponent) {
        if exponent >= 0 {
            let int_len = exponent as usize + 1;
            let (int_part, frac) = if digits.len() > int_len {
                (digits[..int_len].to_string(), digits[int_len..].to_string())
            } else {
                (format!("{digits:0<int_len$}"), "0".to_string())
            };
            format!("{int_part}.{frac}")
        } else {
            let zeros = "0".repeat((-exponent - 1) as usize);
            format!("0.{zeros}{digits}")
        }
    } else {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{}.{rest}E{exponent}", &digits[..1])
    };
    format!("{sign}{body}")
}
