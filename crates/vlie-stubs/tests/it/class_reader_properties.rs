// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the class-file reader (ADR-0407 step 5, REQ-9441): any
//! byte string, a truncated or corrupted real class file among them, yields a
//! stub or an error, never a panic, because the reader faces every jar on a
//! user's classpath.

use proptest::prelude::*;

/// A minimal valid class file header: magic, version 69 (Java 25), and an
/// empty constant pool count, so mutations start close to real input.
const HEADER: &[u8] = &[0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x45, 0x00, 0x01];

proptest! {
    #[test]
    fn reader_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = vlie_stubs::parse_class_from_bytes(&bytes);
    }

    #[test]
    fn reader_never_panics_on_a_mutated_class_header(
        tail in prop::collection::vec(any::<u8>(), 0..256),
        flip in 0usize..10,
    ) {
        let mut bytes = HEADER.to_vec();
        bytes[flip] ^= 0x5A;
        bytes.extend(tail);
        let _ = vlie_stubs::parse_class_from_bytes(&bytes);
    }
}
