// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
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
