// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::JvmString;

use vlie_lexing::lexer::kotlin_literal::{
    kotlin_char_value, kotlin_integer_value, kotlin_string_ref_name, kotlin_template_is_raw,
    kotlin_template_part_value,
};

#[test]
fn quoted_parts_interpret_kotlin_escapes() {
    let part = |text| kotlin_template_part_value(text, false);
    assert_eq!(part(r"a\tb\$c\\"), "a\tb$c\\".into());
    assert_eq!(part(r"\u00410"), "A0".into());
    assert_eq!(part(r"\101\f"), r"\101\f".into());
    assert_eq!(kotlin_template_part_value(r"a\tb", true), r"a\tb".into());
}

#[test]
fn quoted_parts_pair_surrogates_and_keep_lone_ones() {
    let part = |text| kotlin_template_part_value(text, false);
    assert_eq!(part(r"\uD83C\uDF09F"), "\u{1F309}F".into());
    assert_eq!(
        part(r"\uD83C-\uDF09"),
        JvmString::from_units(&[0xD83C, 0x2D, 0xDF09])
    );
}

#[test]
fn character_literals_denote_one_unit() {
    let cases = [
        (r"'a'", 0x61),
        (r"'\n'", 0x0A),
        (r"'\''", 0x27),
        (r"'\$'", 0x24),
        (r"'\uD800'", 0xD800),
        ("''", 0),
    ];
    for (text, unit) in cases {
        assert_eq!(kotlin_char_value(text), unit, "input: {text}");
    }
}

#[test]
fn integers_keep_all_64_bits_and_have_no_octal_form() {
    let cases = [
        ("0123", Some(123)),
        ("1_000L", Some(1000)),
        ("0b1010_1010", Some(0xAA)),
        ("0xFFFF_FFFF_FFFF_FFFFuL", Some(u64::MAX)),
        ("18446744073709551616u", None),
    ];
    for (text, value) in cases {
        assert_eq!(kotlin_integer_value(text), value, "input: {text}");
    }
}

#[test]
fn references_name_their_variable() {
    assert_eq!(kotlin_string_ref_name("$name"), "name");
    assert_eq!(kotlin_string_ref_name("$$name"), "name");
    assert_eq!(kotlin_string_ref_name("$`a b`"), "a b");
    assert!(kotlin_template_is_raw("\"\"\""));
    assert!(kotlin_template_is_raw("$$\"\"\""));
    assert!(!kotlin_template_is_raw("\""));
}
