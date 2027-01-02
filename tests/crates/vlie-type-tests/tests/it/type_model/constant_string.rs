// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::JvmString;
use vlie_type_model::constant::{ConstantString, MAX_KEPT_UNITS};

fn doubled(text: &str, times: usize) -> ConstantString {
    (0..times).fold(text.into(), |text: ConstantString, _| text.concat(&text))
}

/// Thirty constants that each double the one before would take 16
/// gigabytes.
#[test]
fn a_long_string_keeps_its_length_and_no_text() {
    let kept = doubled("0123456789abcdef", 16);
    assert_eq!(kept.utf16_len(), MAX_KEPT_UNITS);
    assert!(kept.text().is_some());
    let long = doubled("0123456789abcdef", 30);
    assert_eq!(long.utf16_len(), 16 << 30);
    assert_eq!(long.text(), None);
    assert_eq!(long.start(), "0123456789abcdef0123");
}

/// The value decides, however it was put together.
#[test]
fn long_strings_are_equal_when_their_units_are() {
    let whole: ConstantString = "ab".repeat(MAX_KEPT_UNITS).into();
    assert_eq!(doubled("ab", 20), whole);
    assert_eq!(doubled("abab", 19), whole);
    let first: ConstantString = "a".into();
    let shifted: ConstantString = format!("{}b", "ba".repeat(MAX_KEPT_UNITS - 1)).into();
    assert_eq!(first.concat(&shifted), whole);

    assert_ne!(doubled("ba", 20), whole);
    assert_ne!(doubled("ab", 21), whole);
    let end = |text: &str| doubled("ab", 20).concat(&text.into());
    assert_ne!(end("a"), end("b"));
    assert_ne!(end("\0"), end("\0\0"));
    assert_eq!(end(""), whole);
}

/// A surrogate pair that two constants share is one character, as in
/// the string that holds both.
#[test]
fn a_pair_split_between_long_strings_joins() {
    let high = JvmString::from_units(&[0xD83D]);
    let low = JvmString::from_units(&[0xDE00]);
    let body = "x".repeat(MAX_KEPT_UNITS);
    let joined = ConstantString::from(body.as_str())
        .concat(&high.clone().into())
        .concat(&low.clone().into());
    assert_eq!(joined, ConstantString::from(format!("{body}\u{1F600}")));
    let split = ConstantString::from(high).concat(&ConstantString::from(low).concat(&joined));
    assert_eq!(
        split,
        ConstantString::from(format!("\u{1F600}{body}\u{1F600}"))
    );
    assert!(split.start().starts_with("\u{1F600}x"));
}

/// The longest value that is kept and the first that isn't, made by one
/// conversion or by joining two.
#[test]
fn a_string_is_kept_up_to_the_limit() {
    let units = |count: usize| ConstantString::from("x".repeat(count));
    for joined in [
        units(MAX_KEPT_UNITS),
        units(MAX_KEPT_UNITS - 1).concat(&units(1)),
        units(MAX_KEPT_UNITS).concat(&units(0)),
    ] {
        assert!(joined.text().is_some());
        assert_eq!(joined, units(MAX_KEPT_UNITS));
    }
    for joined in [
        units(MAX_KEPT_UNITS + 1),
        units(MAX_KEPT_UNITS).concat(&units(1)),
        units(1).concat(&units(MAX_KEPT_UNITS)),
    ] {
        assert_eq!(joined.text(), None);
        assert_eq!(joined.utf16_len(), MAX_KEPT_UNITS + 1);
        assert_eq!(joined, units(MAX_KEPT_UNITS + 1));
    }
}

/// `String.length` counts a character beyond the first plane twice.
#[test]
fn a_length_counts_utf16_units_and_a_start_counts_characters() {
    for (text, units) in [("", 0), ("abc", 3), ("\u{E9}", 1), ("\u{1F600}", 2)] {
        assert_eq!(ConstantString::from(text).utf16_len(), units, "{text}");
    }
    let faces = "\u{1F600}".repeat(21);
    let start = "\u{1F600}".repeat(20);
    assert_eq!(ConstantString::from(faces.as_str()).start(), start);
    let long = ConstantString::from(faces.repeat(MAX_KEPT_UNITS / 21));
    assert_eq!(long.text(), None);
    assert_eq!(long.start(), start);
    assert_eq!(ConstantString::from("short").start(), "short");
    let lone = ConstantString::from(JvmString::from_units(&[0x61, 0xD83D]));
    assert_eq!(lone.start(), "a\u{FFFD}");
}

/// A length that no count holds stays at the largest one.
#[test]
fn a_length_past_the_largest_count_saturates() {
    assert_eq!(doubled("ab", 62).utf16_len(), 1 << 63);
    for times in [63, 64, 200] {
        assert_eq!(doubled("ab", times).utf16_len(), usize::MAX, "{times}");
    }
}
