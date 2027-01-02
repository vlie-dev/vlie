// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The string functions of `kotlin.text` that kotlinc evaluates, on UTF-16
//! code units. Expected values follow the source of the Kotlin standard
//! library and the JDK it calls.

use vlie_constant_evaluation::kotlin_intrinsics::{
    compare_to, is_kotlin_whitespace_unit, string_get, string_intrinsic_unary, trim_margin,
};
use vlie_salsa::JvmString;
use vlie_type_model::constant::{Constant as C, MAX_KEPT_UNITS};

fn text(value: &str) -> C {
    C::String(value.into())
}

fn units(value: &[u16]) -> C {
    C::String(JvmString::from_units(value).into())
}

/// A string one unit past the length that is kept.
fn too_long() -> C {
    text(&"a".repeat(MAX_KEPT_UNITS + 1))
}

fn call(name: &str, receiver: &str) -> Option<C> {
    string_intrinsic_unary(name, &text(receiver))
}

/// Each range of `Character.isWhitespace(c) || Character.isSpaceChar(c)`, as
/// a JDK lists them, and no other unit.
#[test]
fn whitespace_is_what_the_jdk_calls_whitespace_or_a_space_character() {
    let ranges: [(u16, u16); 9] = [
        (0x0009, 0x000D),
        (0x001C, 0x0020),
        (0x00A0, 0x00A0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x2028, 0x2029),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
    ];
    for unit in 0..=u16::MAX {
        let expected = ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(&unit));
        assert_eq!(is_kotlin_whitespace_unit(unit), expected, "U+{unit:04X}");
    }
}

#[test]
fn trimming_drops_whitespace_at_the_ends_it_names() {
    for (receiver, trim, start, end) in [
        ("  a b  ", "a b", "a b  ", "  a b"),
        ("a", "a", "a", "a"),
        ("", "", "", ""),
        (" \t\r\n", "", "", ""),
        ("\u{A0}a\u{202F}", "a", "a\u{202F}", "\u{A0}a"),
        ("\u{2007}", "", "", ""),
        (
            "\u{85}a\u{200B}",
            "\u{85}a\u{200B}",
            "\u{85}a\u{200B}",
            "\u{85}a\u{200B}",
        ),
    ] {
        assert_eq!(call("trim", receiver), Some(text(trim)), "{receiver:?}");
        assert_eq!(
            call("trimStart", receiver),
            Some(text(start)),
            "{receiver:?}"
        );
        assert_eq!(call("trimEnd", receiver), Some(text(end)), "{receiver:?}");
    }
}

#[test]
fn case_mapping_follows_the_root_locale() {
    for (receiver, upper, lower) in [
        ("aBc1", "ABC1", "abc1"),
        ("", "", ""),
        ("stra\u{DF}e", "STRASSE", "stra\u{DF}e"),
        ("\u{FB01}", "FI", "\u{FB01}"),
        ("\u{130}", "\u{130}", "i\u{307}"),
        ("i", "I", "i"),
        ("\u{10428}", "\u{10400}", "\u{10428}"),
        // A capital sigma at the end of a word, and alone.
        (
            "\u{39F}\u{3A3} \u{3A3}",
            "\u{39F}\u{3A3} \u{3A3}",
            "\u{3BF}\u{3C2} \u{3C3}",
        ),
    ] {
        assert_eq!(
            call("uppercase", receiver),
            Some(text(upper)),
            "{receiver:?}"
        );
        assert_eq!(
            call("lowercase", receiver),
            Some(text(lower)),
            "{receiver:?}"
        );
    }
}

/// `"ΟΣ\uD83D Σ".lowercase()` on a JDK: the surrogate ends the first word, so
/// its sigma is final, and the second stands alone.
#[test]
fn a_lone_surrogate_ends_a_word_for_the_final_sigma() {
    let receiver = units(&[0x39F, 0x3A3, 0xD83D, 0x20, 0x3A3]);
    assert_eq!(
        string_intrinsic_unary("lowercase", &receiver),
        Some(units(&[0x3BF, 0x3C2, 0xD83D, 0x20, 0x3C3]))
    );
    assert_eq!(
        string_intrinsic_unary("uppercase", &receiver),
        Some(receiver)
    );
}

#[test]
fn a_surrogate_pair_beside_a_lone_surrogate_still_maps_as_one_letter() {
    // U+10428 is D801 DC28, and its capital U+10400 is D801 DC00.
    let small = units(&[0xDC00, 0xD801, 0xDC28, 0xD801]);
    let capital = units(&[0xDC00, 0xD801, 0xDC00, 0xD801]);
    assert_eq!(
        string_intrinsic_unary("uppercase", &small),
        Some(capital.clone())
    );
    assert_eq!(string_intrinsic_unary("lowercase", &capital), Some(small));
}

#[test]
fn trim_indent_takes_the_smallest_indent_of_the_lines_with_text() {
    for (receiver, expected) in [
        ("\n    a\n      b\n    c\n", "a\n  b\nc"),
        ("  a\n b", " a\nb"),
        ("a\n  b", "a\n  b"),
        ("a", "a"),
        ("  a", "a"),
        ("", ""),
        ("   ", ""),
        ("\n", ""),
        // Blank lines inside stay, cut as far as they reach, and count for
        // no indent.
        ("  a\n\n  b", "a\n\nb"),
        ("  a\n   \n  b", "a\n \nb"),
        ("  a\n \n  b", "a\n\nb"),
        // Only the first and the last line are dropped for being blank.
        ("\n\n  a\n\n", "\na\n"),
        // A tab counts as one character of indent.
        ("\ta\n  b", "a\n b"),
        ("\u{A0}a\n\u{A0}b", "a\nb"),
    ] {
        assert_eq!(
            call("trimIndent", receiver),
            Some(text(expected)),
            "{receiver:?}"
        );
    }
}

/// `CharSequence.lines()` splits at `\r\n`, `\n` and `\r`, and the result is
/// joined with `\n`.
#[test]
fn every_line_break_is_read_as_one() {
    for (receiver, expected) in [
        ("  a\r\n  b", "a\nb"),
        ("  a\r  b", "a\nb"),
        ("  a\n\r  b", "a\n\nb"),
        ("  a\r\r\n  b", "a\n\nb"),
        ("  a\r", "a"),
    ] {
        assert_eq!(
            call("trimIndent", receiver),
            Some(text(expected)),
            "{receiver:?}"
        );
    }
}

#[test]
fn trim_margin_cuts_each_line_after_its_prefix() {
    let margin = |receiver: &str, prefix: &str| {
        trim_margin(&JvmString::from(receiver), &JvmString::from(prefix))
    };
    for (receiver, prefix, expected) in [
        ("\n  |a\n  | b\n", "|", "a\n b"),
        ("|a", "|", "a"),
        ("a|b", "|", "a|b"),
        ("||a", "|", "|a"),
        ("  # a\n  b", "#", " a\n  b"),
        ("  >>a\n  >b", ">>", "a\n  >b"),
        // A prefix may end in a blank, which the line must have too.
        ("  | a\n  |b", "| ", "a\n  |b"),
        ("|a\n\n|b", "|", "a\n\nb"),
        ("|a\n  \n|b", "|", "a\n  \nb"),
        ("   ", "|", ""),
        ("\u{A0}|a", "|", "a"),
        ("  |", "|", ""),
        ("\r\n  ▶a\r  ▶b\r\n", "▶", "a\nb"),
    ] {
        assert_eq!(
            margin(receiver, prefix),
            Some(text(expected)),
            "{receiver:?}, {prefix:?}"
        );
    }
    // `require(marginPrefix.isNotBlank())` throws.
    for blank in ["", " ", "\t\n", "\u{A0}"] {
        assert_eq!(margin("|a", blank), None, "{blank:?}");
    }
}

#[test]
fn trim_margin_without_an_argument_takes_a_bar() {
    assert_eq!(call("trimMargin", "  |a\n  #b"), Some(text("a\n  #b")));
}

#[test]
fn a_function_the_compiler_does_not_evaluate_has_no_value() {
    for name in ["reversed", "trimindent", "capitalize", ""] {
        assert_eq!(call(name, "a"), None, "{name:?}");
    }
    for receiver in [C::Char(97), C::Int(1), C::Boolean(true)] {
        assert_eq!(
            string_intrinsic_unary("trim", &receiver),
            None,
            "{receiver:?}"
        );
    }
}

#[test]
fn a_string_too_long_to_keep_has_no_computed_value() {
    for name in [
        "uppercase",
        "lowercase",
        "trim",
        "trimStart",
        "trimEnd",
        "trimIndent",
        "trimMargin",
    ] {
        assert_eq!(string_intrinsic_unary(name, &too_long()), None, "{name}");
    }
    assert_eq!(string_get(&too_long(), &C::Int(0)), None);
    assert_eq!(compare_to(&too_long(), &text("a")), None);
    assert_eq!(compare_to(&text("a"), &too_long()), None);
}

#[test]
fn an_index_reads_one_utf16_unit() {
    let value = text("a\u{1F600}");
    for (index, expected) in [
        (0, Some(0x61)),
        (1, Some(0xD83D)),
        (2, Some(0xDE00)),
        (3, None),
        (-1, None),
        (i32::MAX, None),
        (i32::MIN, None),
    ] {
        assert_eq!(
            string_get(&value, &C::Int(index)),
            expected.map(C::Char),
            "{index}"
        );
    }
    assert_eq!(string_get(&text(""), &C::Int(0)), None);
    assert_eq!(string_get(&value, &C::Long(0)), None);
    assert_eq!(string_get(&C::Char(97), &C::Int(0)), None);
}

/// `String.compareTo` gives the difference of the first units that differ,
/// or else of the lengths.
#[test]
fn strings_compare_by_their_first_difference() {
    for (a, b, expected) in [
        ("a", "a", 0),
        ("", "", 0),
        ("a", "c", -2),
        ("c", "a", 2),
        ("ab", "abcd", -2),
        ("abcd", "ab", 2),
        ("", "abc", -3),
        ("b", "abc", 1),
        // By units and not by code points: U+1F600 starts with D83D.
        ("\u{1F600}", "\u{FFFD}", 0xD83D - 0xFFFD),
    ] {
        assert_eq!(
            compare_to(&text(a), &text(b)),
            Some(C::Int(expected)),
            "{a:?}, {b:?}"
        );
    }
}
