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

#[cfg(test)]
mod tests {
    use crate::constant::Constant;

    /// The texts are what `String.valueOf` printed on Java 25.0.5.
    #[test]
    fn string_conversion_writes_floating_values_as_java_does() {
        let d = |v: f64| {
            Constant::Double(v)
                .java_string()
                .text()
                .expect("a short text")
                .to_string_lossy()
                .into_owned()
        };
        let f = |v: f32| {
            Constant::Float(v)
                .java_string()
                .text()
                .expect("a short text")
                .to_string_lossy()
                .into_owned()
        };
        for (value, text) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (100.0, "100.0"),
            (1e7, "1.0E7"),
            (9_999_999.0, "9999999.0"),
            (1e-3, "0.001"),
            (1e-4, "1.0E-4"),
            (123_456.789, "123456.789"),
            (1e21, "1.0E21"),
            (2e23, "2.0E23"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (1.0 / 3.0, "0.3333333333333333"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::from_bits(1), "4.9E-324"),
            (12_345_678.9, "1.23456789E7"),
            (0.001_234, "0.001234"),
            (4.35, "4.35"),
            (1e100, "1.0E100"),
            (f64::INFINITY, "Infinity"),
            (f64::NAN, "NaN"),
        ] {
            assert_eq!(d(value), text, "{value:e}");
        }
        for (value, text) in [
            (1.0f32, "1.0"),
            (0.1, "0.1"),
            (1e7, "1.0E7"),
            (9_999_999.0, "9999999.0"),
            (1e-3, "0.001"),
            (f32::MAX, "3.4028235E38"),
            (f32::from_bits(1), "1.4E-45"),
            (1.0 / 3.0, "0.33333334"),
            (16_777_216.0, "1.6777216E7"),
            (0.3, "0.3"),
        ] {
            assert_eq!(f(value), text, "{value:e}");
        }
    }
}
