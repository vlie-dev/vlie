// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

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
