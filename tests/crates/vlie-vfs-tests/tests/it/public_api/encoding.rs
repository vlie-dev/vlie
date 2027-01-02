// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::{Decoded, EditableSource, SourceEncoding};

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
        let source = EditableSource::decode(SourceEncoding::javac(Some(name)), original).unwrap();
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
        ("UTF-16", b"\xfe\xff\xdc\x00"),
        ("Shift_JIS", b"\x81\x30"),
        ("unknown", b"X"),
        ("UTF-8", b"\0"),
    ] {
        assert!(EditableSource::decode(SourceEncoding::javac(Some(name)), bytes).is_err());
    }
    let source = EditableSource::decode(SourceEncoding::javac(Some("US-ASCII")), b"X").unwrap();
    assert!(source.encode("Ω").is_err());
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
fn shift_jis_reports_invalid_lead_trail_and_eof_bytes() {
    let encoding = SourceEncoding::javac(Some("Shift_JIS"));
    let (text, sequences) = decode(&encoding, b"a\x82\xa0\x81\x30\x82\xa2");
    assert_eq!(text, "aあ\u{fffd}0い");
    assert_eq!(sequences, ["4:81"]);
    // Standalone 0x80 is unmappable in JDK Shift_JIS, while 0x81 0x80 is '÷'.
    let (text, sequences) = decode(&encoding, b"\x80\x81\x80\xfd\xfe");
    assert_eq!(text, "\u{fffd}÷\u{fffd}\u{fffd}");
    assert_eq!(sequences, ["0:80", "5:FD", "8:FE"]);
    let (text, sequences) = decode(&encoding, b"a\x81");
    assert_eq!(text, "a\u{fffd}");
    assert_eq!(sequences, ["1:81"]);
}

#[test]
fn utf16_reports_unpaired_surrogates_and_odd_trailing_byte() {
    let utf16 = SourceEncoding::javac(Some("UTF-16"));
    let (text, sequences) = decode(&utf16, b"\xfe\xff\x00a\xdc\x00\x00b\x42");
    assert_eq!(text, "a\u{fffd}b\u{fffd}");
    assert_eq!(sequences, ["1:DC00", "5:42"]);
    let (text, sequences) = decode(&utf16, b"\xff\xfe\x61\x00\x00\xdc\x62\x00\x42");
    assert_eq!(text, "a\u{fffd}b\u{fffd}");
    assert_eq!(sequences, ["1:00DC", "5:42"]);
    // High surrogate at EOF (with and without odd trailing byte).
    let (text, sequences) = decode(&utf16, b"\x00a\xd8\x00");
    assert_eq!(text, "a\u{fffd}");
    assert_eq!(sequences, ["1:D800"]);
    let (text, sequences) = decode(&utf16, b"\x00a\xd8\x00\x42");
    assert_eq!(text, "a\u{fffd}");
    assert_eq!(sequences, ["1:D80042"]);
    // High surrogate followed by non-low surrogate consumes all four bytes,
    // matching JDK UnicodeDecoder.decodeLoop.
    let (text, sequences) = decode(&utf16, b"\xfe\xff\xd8\x00\x00a");
    assert_eq!(text, "\u{fffd}");
    assert_eq!(sequences, ["0:D8000061"]);
    let (text, sequences) = decode(&utf16, b"\xff\xfe\x00\xd8\x61\x00");
    assert_eq!(text, "\u{fffd}");
    assert_eq!(sequences, ["0:00D86100"]);
    let (text, sequences) = decode(&utf16, b"\xfe\xff\xd8\x00\xd8\x3c\xdf\x0d");
    assert_eq!(text, "\u{fffd}\u{fffd}");
    assert_eq!(sequences, ["0:D800D83C", "3:DF0D"]);
    // Fixed-endian siblings UTF-16LE and UTF-16BE share the same decoder.
    let (text, sequences) = decode(
        &SourceEncoding::javac(Some("UTF-16LE")),
        b"\x00\xd8\x61\x00\x42",
    );
    assert_eq!(text, "\u{fffd}\u{fffd}");
    assert_eq!(sequences, ["0:00D86100", "3:42"]);
    let (text, sequences) = decode(
        &SourceEncoding::javac(Some("UTF-16BE")),
        b"\x00a\xd8\x00\x00b\xdc\x00",
    );
    assert_eq!(text, "a\u{fffd}\u{fffd}");
    assert_eq!(sequences, ["1:D8000062", "4:DC00"]);
}

#[test]
fn clean_utf16_with_and_without_bom_reports_nothing() {
    let utf16 = SourceEncoding::javac(Some("UTF-16"));
    for bytes in [
        b"\xff\xfeH\x00i\x00\x3c\xd8\x0d\xdf".as_slice(),
        b"\xfe\xff\x00H\x00i\xd8\x3c\xdf\x0d",
        b"\x00H\x00i\xd8\x3c\xdf\x0d",
    ] {
        let (text, sequences) = decode(&utf16, bytes);
        assert_eq!(text, "Hi🌍");
        assert!(sequences.is_empty());
    }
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

#[test]
fn new_file_encoding_rejects_unsupported_charsets() {
    use std::io::ErrorKind;

    for name in ["unknown", "IBM037"] {
        assert_eq!(
            EditableSource::for_new(SourceEncoding::javac(Some(name)))
                .unwrap_err()
                .kind(),
            ErrorKind::InvalidData,
            "{name}"
        );
    }
    let source = EditableSource::for_new(SourceEncoding::javac(None)).unwrap();
    assert_eq!(source.encode("Ω").unwrap(), b"\xce\xa9");
}

#[test]
fn new_file_encoding_preserves_explicit_byte_order_without_inserting_bom() {
    for (name, expected) in [
        ("UTF-16", b"\x00A\xd8\x3c\xdf\x0d".as_slice()),
        ("UTF-16BE", b"\x00A\xd8\x3c\xdf\x0d"),
        ("UTF-16LE", b"A\x00\x3c\xd8\x0d\xdf"),
    ] {
        let source = EditableSource::for_new(SourceEncoding::javac(Some(name))).unwrap();
        assert_eq!(source.encode("A🌍").unwrap(), expected, "{name}");
    }
}

#[test]
fn new_file_encoding_rejects_unrepresentable_text_and_binary_output() {
    use std::io::ErrorKind;

    for (name, allowed, rejected) in [
        ("US-ASCII", "A", "é"),
        ("ISO-8859-1", "é", "€"),
        ("windows-1252", "€", "Ω"),
        ("Shift_JIS", "あ", "🌍"),
        ("UTF-8", "é", "\0"),
    ] {
        let source = EditableSource::for_new(SourceEncoding::javac(Some(name))).unwrap();
        assert!(source.encode(allowed).is_ok(), "{name}: {allowed:?}");
        assert_eq!(
            source.encode(rejected).unwrap_err().kind(),
            ErrorKind::InvalidData,
            "{name}: {rejected:?}"
        );
    }
}

#[test]
fn fixed_endian_utf16_retains_bom_as_text_and_round_trips() {
    for (name, bytes, prefix, suffix) in [
        (
            "UTF-16LE",
            b"\xff\xfeA\0".as_slice(),
            "\u{feff}A",
            b"B\0".as_slice(),
        ),
        ("UTF-16BE", b"\xfe\xff\0A", "\u{feff}A", b"\0B"),
        ("UTF-16LE", b"A\0", "A", b"B\0"),
        ("UTF-16BE", b"\0A", "A", b"\0B"),
    ] {
        let source = EditableSource::decode(SourceEncoding::javac(Some(name)), bytes).unwrap();
        assert_eq!(source.text, prefix, "{name}");
        assert_eq!(source.encode(&source.text).unwrap(), bytes, "{name}");
        let expected = [bytes, suffix].concat();
        assert_eq!(
            source.encode(&format!("{}B", source.text)).unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn shift_jis_edit_rejects_standalone_u0080_but_preserves_valid_trail_byte() {
    let source = EditableSource::for_new(SourceEncoding::javac(Some("Shift_JIS"))).unwrap();
    assert_eq!(source.encode("÷").unwrap(), [0x81, 0x80]);
    assert_eq!(
        source.encode("\u{0080}").unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
}
