// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A byte-level MethodParameters fixture for public static library calls.

/// A class containing one public static native method with a
/// `MethodParameters` attribute. Missing names keep their parameter slots.
///
/// # Panics
///
/// Panics if the fixture's strings or parameter count exceed the
/// class-file encoding.
pub fn class_with_named_static_method(
    binary_name: &str,
    name: &str,
    descriptor: &str,
    parameter_names: &[Option<&str>],
) -> Vec<u8> {
    let utf8 = |text: &str| {
        let mut bytes = vec![1];
        bytes.extend_from_slice(
            &u16::try_from(text.len())
                .expect("fixture UTF-8 length")
                .to_be_bytes(),
        );
        bytes.extend_from_slice(text.as_bytes());
        bytes
    };
    let mut pool = vec![
        utf8(binary_name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8(name),
        utf8(descriptor),
        utf8("MethodParameters"),
    ];
    let mut slots = Vec::new();
    for parameter in parameter_names {
        let index = if let Some(name) = parameter {
            let index = u16::try_from(pool.len() + 1).expect("fixture constant pool index");
            pool.push(utf8(name));
            index
        } else {
            0
        };
        slots.push(index);
    }
    let count = u8::try_from(slots.len()).expect("fixture parameter count");
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52];
    bytes.extend_from_slice(
        &u16::try_from(pool.len() + 1)
            .expect("fixture constant pool length")
            .to_be_bytes(),
    );
    for entry in pool {
        bytes.extend_from_slice(&entry);
    }
    // Public class, superclass Object, no interfaces or fields, one method.
    for value in [0x21u16, 2, 4, 0, 0, 1] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    // Public static native: neither an implementation nor a Code attribute
    // is required. There is one MethodParameters attribute (pool index 7).
    for value in [0x109u16, 5, 6, 1, 7] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    let attribute_length = 1 + 4 * u32::from(count);
    bytes.extend_from_slice(&attribute_length.to_be_bytes());
    bytes.push(count);
    for slot in slots {
        bytes.extend_from_slice(&slot.to_be_bytes());
        bytes.extend_from_slice(&0u16.to_be_bytes());
    }
    // No class attributes.
    bytes.extend_from_slice(&0u16.to_be_bytes());
    bytes
}
