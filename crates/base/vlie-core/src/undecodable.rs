// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What decoding a source file's bytes found that its encoding can't map
//! (ADR-0546).

use smol_str::SmolStr;

/// The byte sequences of one source file that its encoding can't map, each
/// at the replacement character decoding put in its place.
///
/// The VFS records it when it reads a file from disk, and the file's
/// `SourceFile` input holds it beside the decoded text, so the lexical
/// stage can report each sequence where javac reports it (REQ-8269,
/// REQ-8271).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Undecodable {
    /// The encoding's name as javac prints it: the `-encoding` value as
    /// written, or `UTF-8` where the build states none.
    pub encoding: SmolStr,
    /// Each sequence, in the order of the text.
    pub sequences: Box<[UndecodableSequence]>,
}

/// One byte sequence an encoding can't map.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UndecodableSequence {
    /// The byte offset, in the decoded text, of the U+FFFD that stands for
    /// the sequence.
    pub offset: u32,
    /// The sequence's bytes.
    pub bytes: Box<[u8]>,
}

impl UndecodableSequence {
    /// The bytes as javac prints them, two uppercase hexadecimal digits
    /// each, such as `E282`.
    pub fn hex(&self) -> String {
        self.bytes.iter().map(|b| format!("{b:02X}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_prints_two_uppercase_digits_per_byte() {
        let sequence = UndecodableSequence {
            offset: 0,
            bytes: Box::from([0xE2u8, 0x82, 0x0A].as_slice()),
        };
        assert_eq!(sequence.hex(), "E2820A");
    }
}
