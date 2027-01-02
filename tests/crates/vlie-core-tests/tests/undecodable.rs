// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::UndecodableSequence;

#[test]
fn hex_prints_two_uppercase_digits_per_byte() {
    let sequence = UndecodableSequence {
        offset: 0,
        bytes: Box::from([0xE2u8, 0x82, 0x0A].as_slice()),
    };
    assert_eq!(sequence.hex(), "E2820A");
}

/// A digit pair keeps its leading zero, and no byte has no digits.
#[test]
fn hex_keeps_leading_zeros_and_the_order_of_the_bytes() {
    for (bytes, hex) in [
        (&[][..], ""),
        (&[0x00], "00"),
        (&[0x0F, 0xF0], "0FF0"),
        (&[0xFF, 0x00, 0x80], "FF0080"),
    ] {
        let sequence = UndecodableSequence {
            offset: 7,
            bytes: Box::from(bytes),
        };
        assert_eq!(sequence.hex(), hex);
    }
}
