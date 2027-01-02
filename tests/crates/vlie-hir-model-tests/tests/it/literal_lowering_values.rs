// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_model::lower::{
    parse_java_int_literal, parse_kotlin_int_literal_checked, parse_kotlin_unsigned_literal_checked,
};

fn parse_kotlin_int_literal(text: &str) -> i64 {
    parse_kotlin_int_literal_checked(text).0
}
fn parse_kotlin_unsigned_literal(text: &str) -> u64 {
    parse_kotlin_unsigned_literal_checked(text).0
}

#[test]
fn java_non_decimal_int_literals_denote_their_bits() {
    assert_eq!(parse_java_int_literal("0xFFFFFFFF"), -1);
    assert_eq!(parse_java_int_literal("0xFFFF_FFFF_FFFF_FFFFL"), -1);
    assert_eq!(parse_java_int_literal("0b1010_1010"), 0xaa);
    assert_eq!(parse_java_int_literal("0_17"), 15);
    assert_eq!(parse_java_int_literal("0"), 0);
    assert_eq!(parse_java_int_literal("1_000"), 1000);
    assert_eq!(parse_java_int_literal("2147483648"), 2_147_483_648);
}

#[test]
fn kotlin_int_literals_keep_their_magnitude() {
    assert_eq!(parse_kotlin_int_literal("0xFFFFFFFF"), 4_294_967_295);
    assert_eq!(parse_kotlin_int_literal("0xFFFF_FFFF_FFFF_FFFF"), i64::MAX);
    assert_eq!(parse_kotlin_int_literal("0x8000_0000_0000_0000"), i64::MAX);
    assert_eq!(parse_kotlin_int_literal("99999999999999999999"), i64::MAX);
    assert_eq!(
        parse_kotlin_unsigned_literal("99999999999999999999u"),
        u64::MAX
    );
    assert_eq!(parse_kotlin_int_literal("0b1010_1010"), 0xaa);
    assert_eq!(parse_kotlin_int_literal("1_000L"), 1000);
    assert_eq!(
        parse_kotlin_int_literal("0123"),
        123,
        "Kotlin has no octal literals"
    );
    assert_eq!(parse_kotlin_int_literal("9223372036854775807L"), i64::MAX);
    assert_eq!(parse_kotlin_int_literal("9223372036854775808"), i64::MAX);
    assert_eq!(parse_kotlin_int_literal("9223372036854775808L"), i64::MAX);
}

#[test]
fn kotlin_unsigned_literals_keep_all_64_bits() {
    assert_eq!(parse_kotlin_unsigned_literal("1u"), 1);
    assert_eq!(
        parse_kotlin_unsigned_literal("0xFFFF_FFFF_FFFF_FFFFuL"),
        u64::MAX
    );
    assert_eq!(parse_kotlin_unsigned_literal("4294967296U"), 4_294_967_296);
    assert_eq!(parse_kotlin_unsigned_literal("0b1u"), 1);
}
