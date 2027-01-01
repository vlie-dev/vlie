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

use encoding_rs::{DecoderResult, Encoding};
use smol_str::SmolStr;
use vlie_core::{Undecodable, UndecodableSequence};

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

/// Byte order selection for Java's UTF-16 charsets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Utf16Order {
    /// Java's `UTF-16`: a byte order mark chooses the byte order, and big
    /// endian otherwise.
    Bom,
    /// Java's `UTF-16BE`: big endian with no byte order mark handling.
    Be,
    /// Java's `UTF-16LE`: little endian with no byte order mark handling.
    Le,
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
    /// Java's `UTF-16`, `UTF-16BE`, and `UTF-16LE`, grouping malformed
    /// surrogates and trailing bytes as the Java platform's `UnicodeDecoder`
    /// does.
    Utf16(Utf16Order),
    /// An encoding `encoding_rs` decodes under a WHATWG label for the same
    /// character set.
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
        let charset = match vlie_core::java_charset(name) {
            Some("UTF-8") => Charset::Utf8 { reports: true },
            Some("US-ASCII") => Charset::UsAscii,
            Some("ISO-8859-1") => Charset::Latin1,
            Some("windows-1252") => Charset::Windows1252,
            Some("UTF-16") => Charset::Utf16(Utf16Order::Bom),
            Some("UTF-16BE") => Charset::Utf16(Utf16Order::Be),
            Some("UTF-16LE") => Charset::Utf16(Utf16Order::Le),
            Some(canonical) => WHATWG
                .binary_search_by_key(&canonical, |&(java, _)| java)
                .map_or(Charset::Utf8 { reports: false }, |idx| {
                    Charset::Whatwg(WHATWG[idx].1)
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
            Charset::Utf16(_) => false,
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
                out.text.reserve(bytes.len());
                for &byte in bytes {
                    match byte {
                        0..=0x7F => out.text.push(char::from(byte)),
                        _ => out.undecodable(&[byte]),
                    }
                }
            }
            Charset::Latin1 => out.text.extend(bytes.iter().map(|&b| char::from(b))),
            Charset::Windows1252 => {
                out.text.reserve(bytes.len());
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
            Charset::Utf16(order) => {
                let (big_endian, rest) = match order {
                    Utf16Order::Bom => {
                        if let Some(rest) = bytes.strip_prefix(UTF_16LE_BOM) {
                            (false, rest)
                        } else if let Some(rest) = bytes.strip_prefix(UTF_16BE_BOM) {
                            (true, rest)
                        } else {
                            (true, bytes)
                        }
                    }
                    Utf16Order::Be => (true, bytes),
                    Utf16Order::Le => (false, bytes),
                };
                out.text.reserve(rest.len() / 2);
                decode_utf16(rest, big_endian, &mut out);
            }
            Charset::Whatwg(encoding) => {
                decode_encoding_rs(encoding, bytes, &mut out);
            }
        }
        let reports = !matches!(self.charset, Charset::Utf8 { reports: false });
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
            Charset::Utf16(Utf16Order::Bom) if bytes.starts_with(UTF_16LE_BOM) => UTF_16LE_BOM,
            Charset::Utf16(Utf16Order::Bom) if bytes.starts_with(UTF_16BE_BOM) => UTF_16BE_BOM,
            _ => &[],
        };
        let decoded = encoding.decode(bytes);
        let source = Self {
            text: decoded.text,
            encoding,
            bom,
        };
        // Binary input decodes to empty text, and a lossless round-trip also
        // requires the re-encoded bytes to match the original disk bytes.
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
                bytes.reserve(text.len());
                for ch in text.chars() {
                    bytes.push(u8::try_from(ch).map_err(|_| self.invalid_data())?);
                }
            }
            Charset::Utf16(order) => {
                bytes.reserve(text.len().saturating_mul(2));
                let little_endian = matches!(order, Utf16Order::Le)
                    || (matches!(order, Utf16Order::Bom) && self.bom == UTF_16LE_BOM);
                if little_endian {
                    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
                } else {
                    bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
                }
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
            offset: u32::try_from(self.text.len()).unwrap_or(u32::MAX),
            bytes: Box::from(bytes),
        });
        self.text.push(REPLACEMENT);
    }
}

/// Decode UTF-16 (`UTF-16`, `UTF-16BE`, or `UTF-16LE`) as the Java platform's
/// `UnicodeDecoder` does: a high surrogate followed by a low surrogate decodes
/// to its supplementary scalar value; a high surrogate followed by any
/// non-low-surrogate code unit consumes all four bytes as one malformed
/// sequence; a high surrogate at EOF (with or without one odd trailing byte),
/// an unpaired low surrogate, or a lone odd trailing byte is one malformed
/// sequence.
fn decode_utf16(bytes: &[u8], big_endian: bool, out: &mut Output) {
    let read_unit = |pair: [u8; 2]| {
        if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    };
    let mut i = 0;
    while i + 2 <= bytes.len() {
        let unit = read_unit([bytes[i], bytes[i + 1]]);
        match unit {
            0xD800..=0xDBFF => {
                if i + 4 <= bytes.len() {
                    let low = read_unit([bytes[i + 2], bytes[i + 3]]);
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let code_point =
                            0x10000 + ((u32::from(unit - 0xD800) << 10) | u32::from(low - 0xDC00));
                        if let Some(c) = char::from_u32(code_point) {
                            out.text.push(c);
                        }
                    } else {
                        out.undecodable(&bytes[i..i + 4]);
                    }
                    i += 4;
                } else {
                    out.undecodable(&bytes[i..]);
                    return;
                }
            }
            0xDC00..=0xDFFF => {
                out.undecodable(&bytes[i..i + 2]);
                i += 2;
            }
            _ => {
                if let Some(c) = char::from_u32(u32::from(unit)) {
                    out.text.push(c);
                }
                i += 2;
            }
        }
    }
    if i < bytes.len() {
        out.undecodable(&bytes[i..]);
    }
}

/// Decode `bytes` with `encoding_rs`, recording each malformed byte sequence
/// at the U+FFFD that replaces it.
fn decode_encoding_rs(encoding: &'static Encoding, bytes: &[u8], out: &mut Output) {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    if let Some(cap) = decoder.max_utf8_buffer_length_without_replacement(bytes.len()) {
        out.text.reserve(cap);
    }
    let mut pos = 0;
    loop {
        let chunk_start = out.text.len();
        let (result, read) =
            decoder.decode_to_string_without_replacement(&bytes[pos..], &mut out.text, true);
        pos += read;
        // WHATWG Shift_JIS maps standalone 0x80 to U+0080, while JDK's Shift_JIS
        // rejects 0x80 as unmappable. No other Shift_JIS sequence decodes to
        // U+0080, so replacing U+0080 preserves valid two-byte sequences that
        // use 0x80 as a trail byte (such as 0x81 0x80 -> '÷').
        if encoding == encoding_rs::SHIFT_JIS && out.text[chunk_start..].contains('\u{0080}') {
            let chunk = out.text.split_off(chunk_start);
            for ch in chunk.chars() {
                if ch == '\u{0080}' {
                    out.undecodable(&[0x80]);
                } else {
                    out.text.push(ch);
                }
            }
        }
        match result {
            DecoderResult::InputEmpty => return,
            DecoderResult::OutputFull => {
                let extra = decoder
                    .max_utf8_buffer_length_without_replacement(bytes.len() - pos)
                    .unwrap_or(64)
                    .max(64);
                out.text.reserve(extra);
            }
            DecoderResult::Malformed(len, extra) => {
                let end = pos.saturating_sub(usize::from(extra));
                let start = end.saturating_sub(usize::from(len));
                out.undecodable(&bytes[start..end]);
            }
        }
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

    #[test]
    fn encoding_rs_charsets_report_unmappable_bytes() {
        assert!(
            WHATWG.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "WHATWG table must stay strictly sorted for binary search"
        );
        let (text, sequences) = decode(&SourceEncoding::javac(Some("windows-1251")), b"\xc0");
        assert_eq!(text, "А");
        assert!(sequences.is_empty());
        let (text, sequences) = decode(&SourceEncoding::javac(Some("ISO-8859-3")), b"a\xa5b");
        assert_eq!(text, "a\u{fffd}b");
        assert_eq!(sequences, ["1:A5"]);
    }

    /// A source file holds any bytes at all, so each encoding decodes every
    /// byte string and puts a U+FFFD where it reports a sequence.
    #[test]
    fn any_bytes_decode_with_each_sequence_at_a_replacement_character() {
        // A linear congruential generator, seeded so that a failure repeats.
        let mut state = 4075_u64;
        let mut random = |below: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap() % below
        };
        // Lead and trail bytes of multi-byte encodings, escapes and surrogates.
        let edges = b"\x00\x1B$(B\x80\xA0\xC0\xC3\xD8\xDC\xE0\xED\xEF\xBB\xBF\xF0\xF4\xFF";
        let own = ["UTF-8", "US-ASCII", "ISO-8859-1", "windows-1252", "none"];
        let utf16 = ["UTF-16", "UTF-16BE", "UTF-16LE"];
        let names = WHATWG.iter().map(|(name, _)| *name);
        for name in names.chain(own).chain(utf16) {
            let encoding = SourceEncoding::javac(Some(name));
            for _ in 0..500 {
                let bytes: Vec<u8> = (0..random(24))
                    .map(|_| match random(3) {
                        0 => u8::try_from(random(256)).unwrap(),
                        _ => edges[random(edges.len())],
                    })
                    .collect();
                let decoded = encoding.decode(&bytes);
                for sequence in decoded.undecodable.iter().flat_map(|u| &u.sequences) {
                    let at = sequence.offset as usize;
                    let rest = decoded.text.get(at..);
                    assert!(
                        rest.is_some_and(|rest| rest.starts_with(REPLACEMENT)),
                        "{name}: {bytes:02X?} has no replacement at {at}"
                    );
                }
            }
        }
    }
}
