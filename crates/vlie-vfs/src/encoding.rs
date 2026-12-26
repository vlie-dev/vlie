// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Decoding a source file's bytes with the encoding its build states
//! (ADR-0546).
//!
//! javac decodes every source file of a compilation with the one charset
//! `-encoding` names, UTF-8 where none is given, and reports each byte
//! sequence the charset can't map at the U+FFFD it puts in its place
//! (`BaseFileManager.decode`). A [`SourceEncoding`] does the same for one
//! source root: it decodes with the charset javac would use and records the
//! sequences it reports in an [`Undecodable`]. On disk read:
//!
//! 1. Binary detection: a NUL in the first 8 KiB of an encoding that keeps
//!    ASCII bytes as ASCII leaves the file empty (REQ-1092).
//! 2. A UTF-8 byte order mark is stripped (REQ-1093).
//! 3. The bytes decode with the encoding, and nothing else is tried.

use std::io;
use std::sync::Arc;

use encoding_rs::Encoding;
use smol_str::SmolStr;
use vlie_common::{Undecodable, UndecodableSequence};

const BINARY_DETECTION_SIZE: usize = 8 * 1024;
const UTF_8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF_16LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF_16BE_BOM: &[u8] = &[0xFE, 0xFF];

/// The character U+FFFD that stands for each sequence decoding can't map.
const REPLACEMENT: char = '\u{FFFD}';

/// The encoding a source file decodes with, and the name javac prints for
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceEncoding {
    name: SmolStr,
    charset: Charset,
}

/// How a [`SourceEncoding`] decodes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Charset {
    /// UTF-8, grouping a malformed sequence as the Java platform's decoder
    /// does. `reports` is false where UTF-8 stands in for an encoding Vlie
    /// can't decode, whose own sequences it can't know.
    Utf8 { reports: bool },
    /// US-ASCII: every byte above `0x7F` is a sequence of its own.
    UsAscii,
    /// ISO-8859-1: every byte maps to the code point of its value.
    Latin1,
    /// windows-1252 as the Java platform maps it.
    Windows1252,
    /// Java's `UTF-16`: a byte order mark chooses the byte order, and big
    /// endian otherwise.
    Utf16,
    /// An encoding `encoding_rs` decodes under a WHATWG label for the same
    /// character set, which reports no sequence (ADR-0546).
    Whatwg(&'static Encoding),
}

/// The Java encodings, by canonical name, that `encoding_rs` decodes under a
/// WHATWG label for the same character set. A label whose WHATWG encoding is
/// another character set is absent: WHATWG's `iso-8859-1` and `iso-8859-9`
/// are windows-1252 and windows-1254.
const WHATWG: &[(&str, &Encoding)] = &[
    ("Big5", encoding_rs::BIG5),
    ("EUC-JP", encoding_rs::EUC_JP),
    ("EUC-KR", encoding_rs::EUC_KR),
    ("GB18030", encoding_rs::GB18030),
    ("GBK", encoding_rs::GBK),
    ("IBM866", encoding_rs::IBM866),
    ("ISO-2022-JP", encoding_rs::ISO_2022_JP),
    ("ISO-8859-13", encoding_rs::ISO_8859_13),
    ("ISO-8859-15", encoding_rs::ISO_8859_15),
    ("ISO-8859-16", encoding_rs::ISO_8859_16),
    ("ISO-8859-2", encoding_rs::ISO_8859_2),
    ("ISO-8859-3", encoding_rs::ISO_8859_3),
    ("ISO-8859-4", encoding_rs::ISO_8859_4),
    ("ISO-8859-5", encoding_rs::ISO_8859_5),
    ("ISO-8859-6", encoding_rs::ISO_8859_6),
    ("ISO-8859-7", encoding_rs::ISO_8859_7),
    ("ISO-8859-8", encoding_rs::ISO_8859_8),
    ("KOI8-R", encoding_rs::KOI8_R),
    ("KOI8-U", encoding_rs::KOI8_U),
    ("Shift_JIS", encoding_rs::SHIFT_JIS),
    ("UTF-16BE", encoding_rs::UTF_16BE),
    ("UTF-16LE", encoding_rs::UTF_16LE),
    ("windows-1250", encoding_rs::WINDOWS_1250),
    ("windows-1251", encoding_rs::WINDOWS_1251),
    ("windows-1253", encoding_rs::WINDOWS_1253),
    ("windows-1254", encoding_rs::WINDOWS_1254),
    ("windows-1255", encoding_rs::WINDOWS_1255),
    ("windows-1256", encoding_rs::WINDOWS_1256),
    ("windows-1257", encoding_rs::WINDOWS_1257),
    ("windows-1258", encoding_rs::WINDOWS_1258),
    ("x-MacCyrillic", encoding_rs::X_MAC_CYRILLIC),
    ("x-MacRoman", encoding_rs::MACINTOSH),
    ("x-windows-874", encoding_rs::WINDOWS_874),
];

/// The characters windows-1252 maps `0x80` to `0x9F` to, as the Java
/// platform maps them: `None` for the five bytes it maps to nothing.
/// `0xA0` to `0xFF` map as ISO-8859-1 does.
const WINDOWS_1252_HIGH: [Option<char>; 32] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
];

impl SourceEncoding {
    /// UTF-8, the encoding javac 25 reads a file with when no `-encoding` is
    /// given, named as it prints it.
    pub fn utf8() -> Self {
        Self {
            name: SmolStr::new_static("UTF-8"),
            charset: Charset::Utf8 { reports: true },
        }
    }

    /// The encoding javac decodes with for the `-encoding` value `option`,
    /// as written, or for none.
    ///
    /// A name the Java platform doesn't know decodes as UTF-8 and reports
    /// no sequence, because javac reads no file with it and reports the
    /// name instead (ADR-0545); so does an encoding Vlie has no decoder
    /// for (ADR-0546).
    pub fn javac(option: Option<&str>) -> Self {
        let Some(name) = option else {
            return Self::utf8();
        };
        let charset = match vlie_common::java_charset(name) {
            Some("UTF-8") => Charset::Utf8 { reports: true },
            Some("US-ASCII") => Charset::UsAscii,
            Some("ISO-8859-1") => Charset::Latin1,
            Some("windows-1252") => Charset::Windows1252,
            Some("UTF-16") => Charset::Utf16,
            Some(canonical) => WHATWG
                .iter()
                .find(|(java, _)| *java == canonical)
                .map_or(Charset::Utf8 { reports: false }, |(_, encoding)| {
                    Charset::Whatwg(encoding)
                }),
            None => Charset::Utf8 { reports: false },
        };
        Self {
            name: SmolStr::new(name),
            charset,
        }
    }

    /// The name javac prints for the encoding.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the encoding keeps every ASCII byte as its ASCII character,
    /// so a NUL byte marks a binary file.
    fn ascii_compatible(&self) -> bool {
        match self.charset {
            Charset::Utf16 => false,
            Charset::Whatwg(encoding) => encoding.is_ascii_compatible(),
            _ => true,
        }
    }

    /// Decode `bytes` as javac would, with each sequence the encoding can't
    /// map.
    pub fn decode(&self, bytes: &[u8]) -> Decoded {
        if self.ascii_compatible() && contains_nul(&bytes[..bytes.len().min(BINARY_DETECTION_SIZE)])
        {
            return Decoded::default();
        }
        let mut out = Output::default();
        match self.charset {
            Charset::Utf8 { .. } => {
                decode_utf8(bytes.strip_prefix(UTF_8_BOM).unwrap_or(bytes), &mut out);
            }
            Charset::UsAscii => {
                for &byte in bytes {
                    match byte {
                        0..=0x7F => out.text.push(char::from(byte)),
                        _ => out.undecodable(&[byte]),
                    }
                }
            }
            Charset::Latin1 => out.text.extend(bytes.iter().map(|&b| char::from(b))),
            Charset::Windows1252 => {
                for &byte in bytes {
                    match byte {
                        0x80..=0x9F => match WINDOWS_1252_HIGH[usize::from(byte - 0x80)] {
                            Some(c) => out.text.push(c),
                            None => out.undecodable(&[byte]),
                        },
                        _ => out.text.push(char::from(byte)),
                    }
                }
            }
            Charset::Utf16 => {
                let (encoding, rest) = if let Some(rest) = bytes.strip_prefix(UTF_16LE_BOM) {
                    (encoding_rs::UTF_16LE, rest)
                } else if let Some(rest) = bytes.strip_prefix(UTF_16BE_BOM) {
                    (encoding_rs::UTF_16BE, rest)
                } else {
                    (encoding_rs::UTF_16BE, bytes)
                };
                out.text = encoding.decode_without_bom_handling(rest).0.into_owned();
            }
            Charset::Whatwg(encoding) => {
                out.text = encoding.decode_without_bom_handling(bytes).0.into_owned();
            }
        }
        let reports = !matches!(
            self.charset,
            Charset::Utf8 { reports: false } | Charset::Utf16 | Charset::Whatwg(_)
        );
        Decoded {
            undecodable: (reports && !out.sequences.is_empty()).then(|| {
                Arc::new(Undecodable {
                    encoding: self.name.clone(),
                    sequences: out.sequences.into_boxed_slice(),
                })
            }),
            text: out.text,
        }
    }
}

/// Source text whose original bytes can be reproduced without loss.
#[derive(Debug)]
pub struct EditableSource {
    /// Text decoded with the source root's encoding.
    pub text: String,
    encoding: SourceEncoding,
    bom: &'static [u8],
}

impl EditableSource {
    /// Decode `bytes` with `encoding`, preserving any byte order mark so
    /// [`Self::encode`] can reproduce the file's original disk encoding without
    /// loss.
    ///
    /// # Errors
    ///
    /// Returns an error if `encoding` is unsupported or `bytes` cannot
    /// round-trip through `encoding`.
    pub fn decode(encoding: SourceEncoding, bytes: &[u8]) -> io::Result<Self> {
        let bom = match encoding.charset {
            Charset::Utf8 { reports: false } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unsupported source encoding {}", encoding.name()),
                ));
            }
            Charset::Utf8 { .. } if bytes.starts_with(UTF_8_BOM) => UTF_8_BOM,
            Charset::Utf16 if bytes.starts_with(UTF_16LE_BOM) => UTF_16LE_BOM,
            Charset::Utf16 if bytes.starts_with(UTF_16BE_BOM) => UTF_16BE_BOM,
            _ => &[],
        };
        let decoded = encoding.decode(bytes);
        let source = Self {
            text: decoded.text,
            encoding,
            bom,
        };
        // Binary input decodes to empty text. Some decoders also replace
        // invalid sequences without reporting their offsets.
        if decoded.undecodable.is_some() || source.bytes(&source.text)? != bytes {
            return Err(source.invalid_data());
        }
        Ok(source)
    }

    /// Create an encoder for a brand-new file using `encoding` with no BOM.
    ///
    /// # Errors
    ///
    /// Returns an error if `encoding` is unsupported for lossless encoding.
    pub fn for_new(encoding: SourceEncoding) -> io::Result<Self> {
        if matches!(encoding.charset, Charset::Utf8 { reports: false }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported source encoding {}", encoding.name()),
            ));
        }
        Ok(Self {
            text: String::new(),
            encoding,
            bom: &[],
        })
    }

    /// Encode edited text with the original byte order and mark.
    ///
    /// # Errors
    ///
    /// Returns an error if decoding the result would change the text.
    pub fn encode(&self, text: &str) -> io::Result<Vec<u8>> {
        let bytes = self.bytes(text)?;
        let decoded = self.encoding.decode(&bytes);
        if decoded.undecodable.is_some() || decoded.text != text {
            return Err(self.invalid_data());
        }
        Ok(bytes)
    }

    fn invalid_data(&self) -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "binary data or text that cannot round-trip through {}",
                self.encoding.name()
            ),
        )
    }

    fn bytes(&self, text: &str) -> io::Result<Vec<u8>> {
        let mut bytes = self.bom.to_vec();
        match self.encoding.charset {
            Charset::Utf8 { .. } | Charset::UsAscii => bytes.extend_from_slice(text.as_bytes()),
            Charset::Latin1 => {
                for ch in text.chars() {
                    bytes.push(u8::try_from(ch).map_err(|_| self.invalid_data())?);
                }
            }
            // encoding_rs only decodes UTF-16. Its encoder emits UTF-8.
            Charset::Utf16 => {
                if self.bom == UTF_16LE_BOM {
                    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                } else {
                    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
                }
            }
            Charset::Whatwg(enc) if enc == encoding_rs::UTF_16LE => {
                bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            }
            Charset::Whatwg(enc) if enc == encoding_rs::UTF_16BE => {
                bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
            }
            Charset::Whatwg(_) | Charset::Windows1252 => {
                let enc = if let Charset::Whatwg(enc) = self.encoding.charset {
                    enc
                } else {
                    encoding_rs::WINDOWS_1252
                };
                let (encoded, _, errors) = enc.encode(text);
                if errors {
                    return Err(self.invalid_data());
                }
                bytes.extend_from_slice(&encoded);
            }
        }
        Ok(bytes)
    }
}

impl Default for SourceEncoding {
    fn default() -> Self {
        Self::utf8()
    }
}

/// A file's decoded text and the sequences its encoding couldn't map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    /// The text, with U+FFFD for each sequence the encoding can't map.
    pub text: String,
    /// The sequences, or `None` when there is none to report.
    pub undecodable: Option<Arc<Undecodable>>,
}

#[derive(Default)]
struct Output {
    text: String,
    sequences: Vec<UndecodableSequence>,
}

impl Output {
    /// Put U+FFFD in the text for `bytes`, and record them at it.
    fn undecodable(&mut self, bytes: &[u8]) {
        self.sequences.push(UndecodableSequence {
            offset: self.text.len() as u32,
            bytes: Box::from(bytes),
        });
        self.text.push(REPLACEMENT);
    }
}

/// Decode UTF-8 as the Java platform's decoder does.
///
/// The Java decoder accepts exactly the well-formed UTF-8 Rust accepts, so
/// the valid runs decode with the standard library; only the length of each
/// malformed sequence is the Java decoder's own, from
/// [`java_malformed_length`].
fn decode_utf8(mut bytes: &[u8], out: &mut Output) {
    loop {
        match std::str::from_utf8(bytes) {
            Ok(valid) => {
                out.text.push_str(valid);
                return;
            }
            Err(error) => {
                let (valid, rest) = bytes.split_at(error.valid_up_to());
                // `valid_up_to` ends a well-formed prefix, so it decodes.
                out.text
                    .push_str(std::str::from_utf8(valid).unwrap_or_default());
                let length = java_malformed_length(rest);
                out.undecodable(&rest[..length]);
                bytes = &rest[length..];
            }
        }
    }
}

/// How many bytes the Java platform's UTF-8 decoder reports as one malformed
/// sequence at the start of `rest`, which starts no well-formed character.
///
/// A lead byte and the continuation bytes it is followed by before a byte
/// breaks the sequence, or before the end of the input, are one sequence;
/// an encoded surrogate is one sequence of three bytes; every other byte is
/// one (REQ-4075).
fn java_malformed_length(rest: &[u8]) -> usize {
    let continuation = |b: u8| b & 0xC0 == 0x80;
    let left = rest.len();
    match rest[0] {
        0xE0..=0xEF => {
            let lead = rest[0];
            let second_bad = |b2: u8| (lead == 0xE0 && b2 & 0xE0 == 0x80) || !continuation(b2);
            if left < 3 {
                // The end of the input cuts the sequence.
                if left > 1 && second_bad(rest[1]) {
                    1
                } else {
                    left
                }
            } else if second_bad(rest[1]) {
                1
            } else if !continuation(rest[2]) {
                2
            } else {
                // Three well-formed bytes that encode a surrogate.
                3
            }
        }
        0xF0..=0xF7 => {
            let lead = rest[0];
            let second_bad = |b2: u8| {
                (lead == 0xF0 && !(0x90..=0xBF).contains(&b2))
                    || (lead == 0xF4 && b2 & 0xF0 != 0x80)
                    || !continuation(b2)
            };
            if lead > 0xF4 || (left > 1 && second_bad(rest[1])) {
                1
            } else if left > 2 && !continuation(rest[2]) {
                2
            } else if left < 4 {
                left
            } else {
                3
            }
        }
        _ => 1,
    }
}

fn contains_nul(bytes: &[u8]) -> bool {
    bytes.contains(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_preserve_byte_order_marks_and_legacy_charsets() {
        for (name, original, edited) in [
            (
                "UTF-8",
                b"\xef\xbb\xbfX".as_slice(),
                b"\xef\xbb\xbfX\n".as_slice(),
            ),
            ("UTF-16", b"\xff\xfeX\0", b"\xff\xfeX\0\n\0"),
            ("UTF-16", b"\0X", b"\0X\0\n"),
            ("ISO-8859-1", b"\x80", b"\x80\n"),
            ("windows-1252", b"\x80", b"\x80\n"),
        ] {
            let source =
                EditableSource::decode(SourceEncoding::javac(Some(name)), original).unwrap();
            assert_eq!(
                source.encode(&format!("{}\n", source.text)).unwrap(),
                edited
            );
        }
    }

    #[test]
    fn edits_reject_lossy_input_and_output() {
        for (name, bytes) in [
            ("UTF-16LE", b"X".as_slice()),
            ("unknown", b"X"),
            ("UTF-8", b"\0"),
        ] {
            assert!(EditableSource::decode(SourceEncoding::javac(Some(name)), bytes).is_err());
        }
        let source = EditableSource::decode(SourceEncoding::javac(Some("US-ASCII")), b"X").unwrap();
        assert!(source.encode("Ω").is_err());
    }

    /// The decoded text and each sequence as `offset:HEX`.
    fn decode(encoding: &SourceEncoding, bytes: &[u8]) -> (String, Vec<String>) {
        let decoded = encoding.decode(bytes);
        let sequences = decoded
            .undecodable
            .map(|u| {
                assert_eq!(u.encoding, encoding.name());
                u.sequences
                    .iter()
                    .map(|s| format!("{}:{}", s.offset, s.hex()))
                    .collect()
            })
            .unwrap_or_default();
        (decoded.text, sequences)
    }

    fn utf8(bytes: &[u8]) -> Vec<String> {
        decode(&SourceEncoding::utf8(), bytes).1
    }

    #[test]
    fn valid_utf8_decodes_with_no_sequence() {
        let (text, sequences) = decode(&SourceEncoding::utf8(), "caf\u{e9} \u{20ac} 🌍".as_bytes());
        assert_eq!(text, "café € 🌍");
        assert!(sequences.is_empty());
    }

    #[test]
    fn each_bad_byte_is_one_sequence_at_its_replacement_character() {
        let (text, sequences) = decode(&SourceEncoding::utf8(), b"a\xffb\xe9c\xfe");
        assert_eq!(text, "a\u{fffd}b\u{fffd}c\u{fffd}");
        assert_eq!(sequences, ["1:FF", "5:E9", "9:FE"]);
    }

    /// The sequences javac 25.0.5 prints for each malformed form (REQ-4075).
    #[test]
    fn malformed_utf8_groups_as_the_java_decoder_does() {
        assert_eq!(utf8(b"\xe2\x82b"), ["0:E282"]);
        assert_eq!(utf8(b"\xc0\xaf"), ["0:C0", "3:AF"]);
        assert_eq!(utf8(b"\xed\xa0\x80"), ["0:EDA080"]);
        assert_eq!(utf8(b"\x80\x80"), ["0:80", "3:80"]);
        assert_eq!(utf8(b"\xf4\x90\x80\x80"), ["0:F4", "3:90", "6:80", "9:80"]);
        assert_eq!(utf8(b"\xf0\x9f\x98\""), ["0:F09F98"]);
        assert_eq!(utf8(b"\xe0\x80\x80"), ["0:E0", "3:80", "6:80"]);
        assert_eq!(utf8(b"\xc3("), ["0:C3"]);
    }

    #[test]
    fn a_sequence_the_end_of_the_file_cuts_is_one() {
        assert_eq!(utf8(b"a\xe2\x82"), ["1:E282"]);
        assert_eq!(utf8(b"a\xf0\x9f\x98"), ["1:F09F98"]);
        assert_eq!(utf8(b"a\xc3"), ["1:C3"]);
        assert_eq!(utf8(b"a\xf5\x80"), ["1:F5", "4:80"]);
    }

    #[test]
    fn us_ascii_reports_every_byte_above_7f() {
        let encoding = SourceEncoding::javac(Some("us-ascii"));
        assert_eq!(encoding.name(), "us-ascii");
        let (text, sequences) = decode(&encoding, "é".as_bytes());
        assert_eq!(text, "\u{fffd}\u{fffd}");
        assert_eq!(sequences, ["0:C3", "3:A9"]);
    }

    #[test]
    fn iso_8859_1_maps_every_byte() {
        let (text, sequences) = decode(&SourceEncoding::javac(Some("latin1")), b"\xff\xe9\x80");
        assert_eq!(text, "\u{ff}\u{e9}\u{80}");
        assert!(sequences.is_empty());
    }

    #[test]
    fn windows_1252_reports_its_five_undefined_bytes() {
        let (text, sequences) = decode(
            &SourceEncoding::javac(Some("Cp1252")),
            b"\x81\x8d\x8f\x90\x9d\x80\xe9",
        );
        assert_eq!(text, "\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}€é");
        assert_eq!(sequences, ["0:81", "3:8D", "6:8F", "9:90", "12:9D"]);
    }

    #[test]
    fn an_encoding_only_encoding_rs_decodes_reports_nothing() {
        let (text, sequences) = decode(&SourceEncoding::javac(Some("windows-1251")), b"\xc0");
        assert_eq!(text, "А");
        assert!(sequences.is_empty());
        let (text, sequences) = decode(&SourceEncoding::javac(Some("ISO-8859-3")), b"\xa5");
        assert_eq!(text, "\u{fffd}");
        assert!(sequences.is_empty());
    }

    #[test]
    fn an_unknown_or_undecodable_encoding_decodes_as_utf8_and_reports_nothing() {
        for name in ["UNSUPPORTED", "IBM037"] {
            let (text, sequences) = decode(&SourceEncoding::javac(Some(name)), b"a\xffb");
            assert_eq!(text, "a\u{fffd}b");
            assert!(sequences.is_empty());
        }
    }

    #[test]
    fn a_utf8_byte_order_mark_is_stripped() {
        let (text, _) = decode(&SourceEncoding::utf8(), b"\xef\xbb\xbfHello");
        assert_eq!(text, "Hello");
    }

    #[test]
    fn utf16_reads_only_when_the_build_states_it() {
        let bytes = [0xFF, 0xFE, 0x48, 0x00, 0x69, 0x00];
        assert_eq!(
            decode(&SourceEncoding::javac(Some("UTF-16")), &bytes).0,
            "Hi"
        );
        assert_eq!(
            decode(&SourceEncoding::javac(Some("UTF-16BE")), &[0x00, 0x48]).0,
            "H"
        );
        // UTF-8 sees a binary file, as the NUL bytes say.
        assert_eq!(decode(&SourceEncoding::utf8(), &bytes).0, "");
    }

    #[test]
    fn a_nul_in_the_first_8_kib_marks_a_binary_file() {
        assert_eq!(decode(&SourceEncoding::utf8(), b"Hello\x00World").0, "");
        let mut bytes = vec![b'A'; 8193];
        bytes[5000] = 0;
        assert_eq!(decode(&SourceEncoding::utf8(), &bytes).0, "");
        bytes[5000] = b'A';
        bytes[8192] = 0;
        assert_eq!(decode(&SourceEncoding::utf8(), &bytes).0.len(), 8193);
    }

    #[test]
    fn an_empty_file_decodes_to_nothing() {
        assert_eq!(SourceEncoding::utf8().decode(b""), Decoded::default());
    }
}
