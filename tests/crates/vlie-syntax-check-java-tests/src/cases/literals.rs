// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind::*;

use super::{check, count};
use vlie_core::TargetVersions;

#[test]
fn decimal_integer_bounds_include_only_directly_negated_minimum() {
    for accepted in [
        "2147483647",
        "-2147483648",
        "-2_147_483_648",
        "0L",
        "9223372036854775807L",
        "-9223372036854775808l",
    ] {
        let source = format!("class A {{ long x = {accepted}; }}");
        count(&source, "IntegerOverflow", JIntegerOverflow, 0);
    }
    for rejected in [
        "2147483648",
        "+2147483648",
        "-(2147483648)",
        "-2147483649",
        "9223372036854775808L",
        "-9223372036854775809L",
        "999999999999999999999999",
    ] {
        let source = format!("class A {{ long x = {rejected}; }}");
        count(&source, "IntegerOverflow", JIntegerOverflow, 1);
    }
}

#[test]
fn nondecimal_integer_bounds_are_unsigned_bit_patterns() {
    for accepted in [
        "0xFFFFFFFF",
        "0Xffff_ffff",
        "037777777777",
        "0b11111111111111111111111111111111",
        "0xFFFFFFFFFFFFFFFFL",
        "01777777777777777777777L",
    ] {
        let source = format!("class A {{ long x = {accepted}; }}");
        count(&source, "IntegerOverflow", JIntegerOverflow, 0);
    }
    for rejected in [
        "0x100000000",
        "040000000000",
        "0b100000000000000000000000000000000",
        "0x10000000000000000L",
        "02000000000000000000000L",
    ] {
        let source = format!("class A {{ long x = {rejected}; }}");
        count(&source, "IntegerOverflow", JIntegerOverflow, 1);
    }
}

#[test]
fn decimal_float_range_checks_the_declared_precision() {
    for accepted in [
        "3.4028235e38f",
        "1.7976931348623157e308",
        "1.4e-45F",
        "4.9e-324D",
        "0.0e-1000",
        "0.0e-1000f",
        "0f",
        "0d",
        "0.0f",
        "0.0D",
    ] {
        let source = format!("class A {{ double x = {accepted}; }}");
        count(&source, "FloatRange", JFloatOverflow, 0);
        count(&source, "FloatRange", JFloatUnderflow, 0);
    }
    for (rejected, code) in [
        ("3.4028236e38f", JFloatOverflow),
        ("1.8e308d", JFloatOverflow),
        ("1e-46f", JFloatUnderflow),
        ("1e-325D", JFloatUnderflow),
    ] {
        let source = format!("class A {{ double x = {rejected}; }}");
        let diagnostics = check(&source, "FloatRange", code, TargetVersions::default());
        assert_eq!(diagnostics.len(), 1, "{source}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            rejected
        );
    }
}

#[test]
fn hexadecimal_float_range_checks_rounding_and_nonzero_significand() {
    for accepted in [
        "0x1.fffffep127f",
        "0x1.fffffffffffffp1023",
        "0x1p-149f",
        "0x1p-1074",
        "0x0p-9999",
        "0x0.0p-9999f",
    ] {
        let source = format!("class A {{ double x = {accepted}; }}");
        count(&source, "FloatRange", JFloatOverflow, 0);
        count(&source, "FloatRange", JFloatUnderflow, 0);
    }
    for (rejected, code) in [
        ("0x1.ffffffp127f", JFloatOverflow),
        ("0x1.fffffffffffff8p1023", JFloatOverflow),
        ("0x1p-150f", JFloatUnderflow),
        ("0x1p-1075", JFloatUnderflow),
        ("0x0.ep-2000", JFloatUnderflow),
        ("0X0.EP-2000F", JFloatUnderflow),
    ] {
        let source = format!("class A {{ double x = {rejected}; }}");
        let diagnostics = check(&source, "FloatRange", code, TargetVersions::default());
        assert_eq!(diagnostics.len(), 1, "{source}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            rejected
        );
    }
}

#[test]
fn escaped_float_spelling_preserves_raw_diagnostic_ranges() {
    for accepted in [
        r"0x1p\u0031\u0032\u0037f",
        r"0x0\u002e0p-9999f",
        r"0x\u0030p-9999",
        r"0x\u0031p-1074",
        r"0\u002e0e-1000",
        r"1\u005f0.5",
    ] {
        let source = format!("class A {{ double x = {accepted}; }}");
        count(&source, "FloatRange", JFloatOverflow, 0);
        count(&source, "FloatRange", JFloatUnderflow, 0);
    }
    for (rejected, code) in [
        (r"0x1p\u0031\u0032\u0038f", JFloatOverflow),
        (r"0x1p-\u0031\u0035\u0030f", JFloatUnderflow),
        (r"0x0.\u0065p-2000", JFloatUnderflow),
        (r"0x1p\u0031\u0030\u0032\u0034", JFloatOverflow),
        (r"1e\u0033\u0030\u0039", JFloatOverflow),
        (r"1e-\u0033\u0032\u0035", JFloatUnderflow),
    ] {
        let source = format!("class A {{ double x = {rejected}; }}");
        let diagnostics = check(&source, "FloatRange", code, TargetVersions::default());
        assert_eq!(diagnostics.len(), 1, "{source}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            rejected
        );
        let other = if code == JFloatOverflow {
            JFloatUnderflow
        } else {
            JFloatOverflow
        };
        count(&source, "FloatRange", other, 0);
    }
}

#[test]
fn escaped_integer_spelling_preserves_bounds_and_negated_minimum() {
    for accepted in [
        r"-214748364\u0038",
        r"-922337203685477580\u0038L",
        r"0xFFFF\u0046FFF",
    ] {
        count(
            &format!("class A {{ long x = {accepted}; }}"),
            "IntegerOverflow",
            JIntegerOverflow,
            0,
        );
    }
    for rejected in [
        r"214748364\u0038",
        r"0x10000000\u0030",
        r"922337203685477580\u0038L",
    ] {
        let source = format!("class A {{ long x = {rejected}; }}");
        let diagnostics = check(
            &source,
            "IntegerOverflow",
            JIntegerOverflow,
            TargetVersions::default(),
        );
        assert_eq!(diagnostics.len(), 1, "{source}");
        let range = diagnostics[0].range;
        assert_eq!(
            &source[usize::from(range.start())..usize::from(range.end())],
            rejected
        );
    }
}
