// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Minimal class-file fixtures for tests of declaration identity.

/// A public class at `major`, with no fields or methods, whose names are
/// JVM internal names. `member` gives the outer class's internal name and
/// the member's simple name when this is a public static member class.
/// A literal dollar in a binary name does not imply membership.
pub fn class_file(
    name: &str,
    superclass: &str,
    major: u16,
    member: Option<(&str, &str)>,
) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut bytes = vec![1];
        bytes.extend((s.len() as u16).to_be_bytes());
        bytes.extend(s.as_bytes());
        bytes
    };
    let mut pool = vec![utf8(name), vec![7, 0, 1], utf8(superclass), vec![7, 0, 3]];
    if let Some((outer, simple)) = member {
        pool.extend([
            utf8(outer),
            vec![7, 0, 5],
            utf8(simple),
            utf8("InnerClasses"),
        ]);
    }
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    bytes.extend(major.to_be_bytes());
    bytes.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in pool {
        bytes.extend(entry);
    }
    // ACC_PUBLIC | ACC_SUPER, this #2, superclass #4, then empty interfaces,
    // fields and methods, followed by the class attribute count.
    for value in [0x21u16, 2, 4, 0, 0, 0, u16::from(member.is_some())] {
        bytes.extend(value.to_be_bytes());
    }
    if member.is_some() {
        // InnerClasses (#8), with one entry naming this class (#2),
        // outer (#6), simple name (#7), and ACC_PUBLIC | ACC_STATIC.
        bytes.extend([0, 8, 0, 0, 0, 10, 0, 1, 0, 2, 0, 6, 0, 7, 0, 9]);
    }
    bytes
}
