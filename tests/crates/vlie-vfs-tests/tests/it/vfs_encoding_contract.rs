// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::{
    SourceEncoding,
    encoding::{REPLACEMENT, WHATWG},
};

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
