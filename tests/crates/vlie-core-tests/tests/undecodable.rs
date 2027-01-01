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
