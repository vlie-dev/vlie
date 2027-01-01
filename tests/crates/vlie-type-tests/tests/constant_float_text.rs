// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::constant::Constant;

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
