// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use proptest::prelude::*;
use smol_str::SmolStr;

use vlie_core::JvmString;

#[test]
fn lone_surrogates_keep_their_value_and_pair_when_joined() {
    let high = JvmString::from_units(&[0xD83D]);
    let low = JvmString::from_units(&[0xDE00]);
    assert_ne!(high, low);
    assert_eq!(high.as_str(), None);
    assert_eq!(high.concat(&low), JvmString::from("\u{1F600}"));
    assert_eq!(format!("{high:?}"), r#""\u{d83d}""#);
}

/// Byte sequences from JVMS 4.4.7.
#[test]
fn modified_utf8_encodes_nul_and_surrogates_as_a_class_file_does() {
    assert_eq!(
        JvmString::from("a\0").to_modified_utf8(),
        [0x61, 0xC0, 0x80]
    );
    assert_eq!(JvmString::from("\u{e9}").to_modified_utf8(), [0xC3, 0xA9]);
    assert_eq!(
        JvmString::from("\u{1F600}").to_modified_utf8(),
        [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]
    );
    assert_eq!(
        JvmString::from_units(&[0xD800]).to_modified_utf8(),
        [0xED, 0xA0, 0x80]
    );
}

/// Text and its units are one value, however it was made.
#[test]
fn a_string_is_the_sequence_of_its_units() {
    let text = "a\u{1F600}";
    let units = [0x61, 0xD83D, 0xDE00];
    let string = JvmString::from_units(&units);
    assert_eq!(string, JvmString::from(text));
    assert_eq!(string, JvmString::from(text.to_owned()));
    assert_eq!(string, JvmString::from(SmolStr::new(text)));
    assert_eq!(string.as_str(), Some(text));
    assert_eq!(string.to_units(), units);
    assert_eq!(string.utf16_len(), 3);
    assert_eq!(string.to_string_lossy(), text);
    assert_eq!(JvmString::from_units(&[]), JvmString::from(""));
    assert_eq!(JvmString::from("").utf16_len(), 0);
}

#[test]
fn a_lone_surrogate_has_units_but_no_text() {
    // A pair in the wrong order is two lone surrogates.
    let units = [0x61, 0xDE00, 0xD83D, 0x62];
    let string = JvmString::from_units(&units);
    assert_eq!(string.as_str(), None);
    assert_eq!(string.to_units(), units);
    assert_eq!(string.utf16_len(), 4);
    assert_eq!(string.to_string_lossy(), "a\u{FFFD}\u{FFFD}b");
}

#[test]
fn a_concatenation_keeps_a_surrogate_that_finds_no_partner() {
    let high = JvmString::from_units(&[0xD83D]);
    let text = JvmString::from("x");
    assert_eq!(JvmString::from("a").concat(&text), JvmString::from("ax"));
    assert_eq!(high.concat(&text).to_units(), [0xD83D, 0x78]);
    assert_eq!(text.concat(&high).to_units(), [0x78, 0xD83D]);
    assert_eq!(high.concat(&high).as_str(), None);
}

/// A lone surrogate changes how itself is shown, and no other character.
#[test]
fn a_string_with_a_lone_surrogate_shows_its_text_as_any_other() {
    let text = "it's \"a\" \\ \n\t\u{1F600}";
    let shown = r#"it's \"a\" \\ \n\t"#;
    assert_eq!(
        format!("{:?}", JvmString::from(text)),
        format!("\"{shown}\u{1F600}\"")
    );
    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0xDC00);
    assert_eq!(
        format!("{:?}", JvmString::from_units(&units)),
        format!("\"{shown}\u{1F600}\\u{{dc00}}\"")
    );
}

/// The units that modified UTF-8 `bytes` spell, by the three forms of JVMS
/// 4.4.7.
fn units_of_modified_utf8(bytes: &[u8]) -> Vec<u16> {
    let mut units = Vec::new();
    let mut rest = bytes;
    while let [first, after @ ..] = rest {
        let follow = |at: usize| {
            assert_eq!(after[at] & 0xC0, 0x80, "a byte that continues");
            u16::from(after[at] & 0x3F)
        };
        let (unit, length) = match first {
            0x01..=0x7F => (u16::from(*first), 0),
            0xC0..=0xDF => (u16::from(first & 0x1F) << 6 | follow(0), 1),
            0xE0..=0xEF => (
                u16::from(first & 0x0F) << 12 | follow(0) << 6 | follow(1),
                2,
            ),
            _ => panic!("{first:#x} starts no character of modified UTF-8"),
        };
        units.push(unit);
        rest = &after[length..];
    }
    units
}

/// The first and the last unit of each length.
#[test]
fn each_unit_takes_the_bytes_of_its_range() {
    for (unit, bytes) in [
        (0x0000, &[0xC0, 0x80][..]),
        (0x0001, &[0x01]),
        (0x007F, &[0x7F]),
        (0x0080, &[0xC2, 0x80]),
        (0x07FF, &[0xDF, 0xBF]),
        (0x0800, &[0xE0, 0xA0, 0x80]),
        (0xFFFF, &[0xEF, 0xBF, 0xBF]),
    ] {
        assert_eq!(
            JvmString::from_units(&[unit]).to_modified_utf8(),
            bytes,
            "{unit:#x}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(204),
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn prop_any_units_survive_modified_utf8_and_a_cut(
        units in prop::collection::vec(
            prop_oneof![any::<u16>(), 0xD7F0u16..0xE010, 0u16..0x90],
            0..24,
        ),
        cut in any::<prop::sample::Index>(),
    ) {
        let string = JvmString::from_units(&units);
        prop_assert_eq!(&string.to_units(), &units);
        prop_assert_eq!(string.utf16_len(), units.len());
        prop_assert_eq!(string.as_str().is_some(), String::from_utf16(&units).is_ok());
        prop_assert_eq!(&units_of_modified_utf8(&string.to_modified_utf8()), &units);
        let (left, right) = units.split_at(cut.index(units.len() + 1));
        prop_assert_eq!(
            JvmString::from_units(left).concat(&JvmString::from_units(right)),
            string
        );
    }
}
