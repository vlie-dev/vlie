// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_class_file::class_references::NamePool;

/// A class file's header and constant pool, of the text entries
/// `texts`, a class entry that names the first, and a long before them.
fn pool(texts: &[&str]) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((texts.len() as u16 + 4).to_be_bytes());
    out.extend([5, 0, 0, 0, 0, 0, 0, 0, 1]);
    out.extend([7, 0, 4]);
    for text in texts {
        out.push(1);
        out.extend((text.len() as u16).to_be_bytes());
        out.extend(text.as_bytes());
    }
    out
}

#[test]
fn class_read_guard_hashes_each_referenced_text_slot_once() {
    let mut bytes = pool(&["Name"]);
    bytes.extend([7, 0, 4]);
    bytes[9] += 1;
    assert_eq!(NamePool::read(&bytes).unwrap().class_names().count(), 1);
}
