// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::{EditableSource, SourceEncoding};

// Supported Java charset names are the contract; use an independent list
// to catch an omitted or unsorted encoder table entry through public APIs.
const NAMES: &[&str] = &[
    "Big5",
    "EUC-JP",
    "EUC-KR",
    "GB18030",
    "GBK",
    "IBM866",
    "ISO-2022-JP",
    "ISO-8859-13",
    "ISO-8859-15",
    "ISO-8859-16",
    "ISO-8859-2",
    "ISO-8859-3",
    "ISO-8859-4",
    "ISO-8859-5",
    "ISO-8859-6",
    "ISO-8859-7",
    "ISO-8859-8",
    "KOI8-R",
    "KOI8-U",
    "Shift_JIS",
    "windows-1250",
    "windows-1251",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "windows-1258",
    "x-MacCyrillic",
    "x-MacRoman",
    "x-windows-874",
];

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
    for name in NAMES {
        let source = EditableSource::for_new(SourceEncoding::javac(Some(name)))
            .unwrap_or_else(|error| panic!("{name} must be supported: {error}"));
        assert_eq!(source.encode("A").unwrap(), b"A", "{name}");
    }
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
    let names = NAMES.iter().copied();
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
                    rest.is_some_and(|rest| rest.starts_with('\u{FFFD}')),
                    "{name}: {bytes:02X?} has no replacement at {at}"
                );
            }
        }
    }
}

#[test]
fn malformed_multibyte_input_keeps_all_replacements_when_output_grows() {
    for (name, invalid) in [("Shift_JIS", 0x80), ("EUC-JP", 0xff), ("GB18030", 0xff)] {
        let mut bytes = vec![invalid; 4096];
        bytes.extend_from_slice(b"end");
        let decoded = SourceEncoding::javac(Some(name)).decode(&bytes);
        assert_eq!(
            decoded.text,
            format!("{}end", "\u{FFFD}".repeat(4096)),
            "{name}"
        );
        let record = decoded.undecodable.unwrap();
        assert_eq!(record.sequences.len(), 4096, "{name}");
        for (index, sequence) in record.sequences.iter().enumerate() {
            assert_eq!(
                sequence.offset as usize,
                index * 3,
                "{name}, sequence {index}"
            );
            assert_eq!(
                sequence.bytes.as_ref(),
                [invalid],
                "{name}, sequence {index}"
            );
        }
    }
}
