// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `FixtureHeaderEncoding`, `FixtureHeaderSplit`,
//! and `fixture_source_hash` (`verdict.rs`).

use vlie_fixtures::{FixtureHeaderEncoding, FixtureHeaderSplit, fixture_source_hash};

fn u16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

fn u16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn header_encoding_bom_and_encode_header_cover_ascii_utf16le_and_utf16be() {
    let ascii = FixtureHeaderEncoding::Ascii;
    assert_eq!(ascii.bom(), b"");
    assert_eq!(ascii.encode_header("//! hi\n"), b"//! hi\n");

    let le = FixtureHeaderEncoding::Utf16 {
        bom: &[0xFF, 0xFE],
        big_endian: false,
    };
    assert_eq!(le.bom(), &[0xFFu8, 0xFE]);
    assert_eq!(le.encode_header("//! hi\n"), u16le("//! hi\n"));

    let be = FixtureHeaderEncoding::Utf16 {
        bom: &[0xFE, 0xFF],
        big_endian: true,
    };
    assert_eq!(be.bom(), &[0xFEu8, 0xFF]);
    assert_eq!(be.encode_header("//! hi\n"), u16be("//! hi\n"));
}

#[test]
fn header_split_parses_ascii_including_non_utf8_header_and_trailing_body() {
    let raw = b"//! release: 21\n//! bad: \xff\nclass A {}\n//! not-leading: x\n";
    let split = FixtureHeaderSplit::parse(raw);
    assert_eq!(split.encoding, FixtureHeaderEncoding::Ascii);
    assert_eq!(split.lines.len(), 2);
    assert_eq!(split.lines[0].0.as_deref(), Some("//! release: 21\n"));
    assert_eq!(split.lines[0].1, b"//! release: 21\n");
    assert_eq!(split.lines[1].0, None);
    assert_eq!(split.lines[1].1, b"//! bad: \xff\n");
    assert_eq!(split.body, b"class A {}\n//! not-leading: x\n");
}

#[test]
fn header_split_handles_header_only_and_body_only_inputs() {
    let body_only = FixtureHeaderSplit::parse(b"class A {}\n");
    assert_eq!(body_only.encoding, FixtureHeaderEncoding::Ascii);
    assert!(body_only.lines.is_empty());
    assert_eq!(body_only.body, b"class A {}\n");

    let header_only = FixtureHeaderSplit::parse(b"//! expect: none");
    assert_eq!(header_only.lines.len(), 1);
    assert_eq!(header_only.lines[0].0.as_deref(), Some("//! expect: none"));
    assert_eq!(header_only.body, b"");

    let empty = FixtureHeaderSplit::parse(b"");
    assert_eq!(empty.encoding, FixtureHeaderEncoding::Ascii);
    assert!(empty.lines.is_empty());
    assert_eq!(empty.body, b"");
}

#[test]
fn header_split_detects_all_four_utf16_variants_and_unpaired_surrogates() {
    let le_bom = [&[0xFF, 0xFE][..], &u16le("//! a: 1\nclass A {}\n")].concat();
    let split = FixtureHeaderSplit::parse(&le_bom);
    assert_eq!(
        split.encoding,
        FixtureHeaderEncoding::Utf16 {
            bom: &[0xFF, 0xFE],
            big_endian: false,
        }
    );
    assert_eq!(split.lines.len(), 1);
    assert_eq!(split.lines[0].0.as_deref(), Some("//! a: 1\n"));
    assert_eq!(split.body, u16le("class A {}\n").as_slice());

    let be_bom = [&[0xFE, 0xFF][..], &u16be("//! a: 1\nclass A {}\n")].concat();
    let split = FixtureHeaderSplit::parse(&be_bom);
    assert_eq!(
        split.encoding,
        FixtureHeaderEncoding::Utf16 {
            bom: &[0xFE, 0xFF],
            big_endian: true,
        }
    );
    assert_eq!(split.lines[0].0.as_deref(), Some("//! a: 1\n"));
    assert_eq!(split.body, u16be("class A {}\n").as_slice());

    let le_no_bom = u16le("//! a: 1\nclass A {}\n");
    let split = FixtureHeaderSplit::parse(&le_no_bom);
    assert_eq!(
        split.encoding,
        FixtureHeaderEncoding::Utf16 {
            bom: &[],
            big_endian: false,
        }
    );
    assert_eq!(split.lines.len(), 1);

    let be_no_bom = u16be("//! a: 1\nclass A {}\n");
    let split = FixtureHeaderSplit::parse(&be_no_bom);
    assert_eq!(
        split.encoding,
        FixtureHeaderEncoding::Utf16 {
            bom: &[],
            big_endian: true,
        }
    );
    assert_eq!(split.lines.len(), 1);

    // A UTF-16 BOM without a UTF-16 header prefix falls back to Ascii with empty lines.
    let bom_body_only = [&[0xFF, 0xFE][..], &u16le("class A {}\n")].concat();
    let split = FixtureHeaderSplit::parse(&bom_body_only);
    assert_eq!(split.encoding, FixtureHeaderEncoding::Ascii);
    assert!(split.lines.is_empty());
    assert_eq!(split.body, bom_body_only.as_slice());

    // Unpaired surrogate inside a UTF-16 header line yields `None` for decoded text
    // while still capturing the raw slice cleanly.
    let mut bad_surrogate = u16be("//! bad: ");
    bad_surrogate.extend_from_slice(&0xD800u16.to_be_bytes());
    bad_surrogate.extend_from_slice(&u16be("\nclass A {}\n"));
    let split = FixtureHeaderSplit::parse(&bad_surrogate);
    assert_eq!(split.lines.len(), 1);
    assert_eq!(split.lines[0].0, None);
    assert_eq!(split.body, u16be("class A {}\n").as_slice());
}

#[test]
fn source_hash_is_sixteen_lowercase_hex_chars_and_ignores_non_input_headers() {
    let body = b"class A {}\n";
    let base = fixture_source_hash(body);
    assert_eq!(base.len(), 16);
    assert!(base.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));

    for non_input in [
        "//! verdict: javac 25 accept h=00\n",
        "//! expect: none\n",
        "//! from: upstream/Test.java\n",
        "//! varies: release level\n",
        "//! tests: J01001\n",
        "//! at: J01001@1:1\n",
    ] {
        let full = format!("{non_input}class A {{}}\n");
        assert_eq!(
            fixture_source_hash(full.as_bytes()),
            base,
            "non-input header should not change hash: {non_input:?}"
        );
    }
    assert_ne!(base, fixture_source_hash(b"class B {}\n"));
}

#[test]
fn source_hash_covers_every_one_of_the_thirteen_compiler_input_keys() {
    let body = "class A {}\n";
    for input in [
        "//! release: 8\n",
        "//! source: 8\n",
        "//! preview: true\n",
        "//! language-version: 2.2\n",
        "//! xlint: all\n",
        "//! options: --add-modules m\n",
        "//! module-options: :app -nowarn\n",
        "//! kotlin-module-name: core-lib\n",
        "//! module-source-path: none\n",
        "//! class-output: none\n",
        "//! processors: lombok\n",
        "//! api-version: 2.1\n",
        "//! kotlin-compiler: 2.4.20\n",
    ] {
        let with_input = format!("{input}{body}");
        assert_ne!(
            fixture_source_hash(body.as_bytes()),
            fixture_source_hash(with_input.as_bytes()),
            "input key must affect hash: {input:?}"
        );
        assert_eq!(
            fixture_source_hash(with_input.as_bytes()),
            fixture_source_hash(format!("//! expect: none\n{input}//! from: X\n{body}").as_bytes()),
            "surrounding metadata must not disturb hash: {input:?}"
        );
    }
}

#[test]
fn source_hash_tracks_edits_spacing_and_raw_non_utf8_bytes() {
    for (before, after) in [
        ("//! source: 8\n", "//! source: 9\n"),
        ("//! processors: lombok\n", "//! processors: other\n"),
        ("//! language-version: 2.2\n", "//! language-version: 2.4\n"),
        ("//! api-version: 2.0\n", "//! api-version: 2.2\n"),
        (
            "//! module-options: :app -nowarn\n",
            "//! module-options: :app -Werror\n",
        ),
    ] {
        assert_ne!(
            fixture_source_hash(format!("{before}class A {{}}\n").as_bytes()),
            fixture_source_hash(format!("{after}class A {{}}\n").as_bytes()),
            "{before:?} vs {after:?}"
        );
    }

    for spaced in ["//!source: 8\n", "//!  source : 8\n"] {
        assert_ne!(
            fixture_source_hash(b"class A {}\n"),
            fixture_source_hash(format!("{spaced}class A {{}}\n").as_bytes()),
            "spaced: {spaced:?}"
        );
    }

    // Two bodies differing only in non-UTF-8 bytes still hash apart.
    assert_ne!(
        fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xff\n}\n"),
        fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xfe\n}\n")
    );
}

#[test]
fn utf16_source_hash_distinguishes_bom_endianness_and_odd_trailing_bytes() {
    let with_le_bom = [
        &[0xFF, 0xFE][..],
        &u16le(
            "//! options: -encoding UTF-16\n//! verdict: javac 25.0.5 accept h=00\nclass A {}\n",
        ),
    ]
    .concat();
    let with_le_bom_no_verdict = [
        &[0xFF, 0xFE][..],
        &u16le("//! options: -encoding UTF-16\nclass A {}\n"),
    ]
    .concat();
    assert_eq!(
        fixture_source_hash(&with_le_bom),
        fixture_source_hash(&with_le_bom_no_verdict)
    );

    let with_be_bom = [
        &[0xFE, 0xFF][..],
        &u16be("//! options: -encoding UTF-16\nclass A {}\n"),
    ]
    .concat();
    let without_bom = u16be("//! options: -encoding UTF-16\nclass A {}\n");
    assert_ne!(
        fixture_source_hash(&with_le_bom),
        fixture_source_hash(&with_be_bom)
    );
    assert_ne!(
        fixture_source_hash(&with_be_bom),
        fixture_source_hash(&without_bom)
    );

    let odd_1 = [without_bom.as_slice(), b"\x42"].concat();
    let odd_2 = [without_bom.as_slice(), b"\x43"].concat();
    assert_ne!(fixture_source_hash(&odd_1), fixture_source_hash(&odd_2));
}
