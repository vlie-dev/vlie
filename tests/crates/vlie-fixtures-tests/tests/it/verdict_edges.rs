// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional boundary tests for `verdict.rs` and `reference.rs`.

use vlie_core::{JavaVersion, KotlinVersion};
use vlie_fixtures::{
    FixtureCompiler, FixtureHeaderEncoding, FixtureHeaderSplit, ReferencePins, Verdict,
    VerdictDiagnostic, fixture_source_hash,
};

fn u16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn u16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

#[test]
fn verdict_parse_handles_tabs_multiple_spaces_and_at_sign_inside_key() {
    let raw = "  javac\t27.0.1.1\treject\th=abcdef0123456789\t\
               compiler.err.foo@bar(frag,-)@12:34   compiler.warn.baz@99999:12345  ";
    let parsed = Verdict::parse(raw).unwrap();
    assert_eq!(parsed.compiler, "javac");
    assert_eq!(parsed.version, "27.0.1.1");
    assert!(!parsed.accepts);
    assert_eq!(parsed.source_hash, "abcdef0123456789");
    assert_eq!(
        parsed.diagnostics,
        vec![
            VerdictDiagnostic {
                line: 12,
                column: 34,
                key: "compiler.err.foo@bar".into(),
                fragment: Some("frag".into()),
                kind: None,
            },
            VerdictDiagnostic {
                line: 99999,
                column: 12345,
                key: "compiler.warn.baz".into(),
                fragment: None,
                kind: None,
            },
        ]
    );
    assert_eq!(Verdict::parse(&parsed.render()), Ok(parsed));
}

#[test]
fn utf16_header_split_handles_header_without_newline_and_trailing_odd_byte() {
    // Header-only UTF-16 LE without trailing newline.
    let no_nl = u16le("//! expect: none");
    let split = FixtureHeaderSplit::parse(&no_nl);
    assert_eq!(
        split.encoding,
        FixtureHeaderEncoding::Utf16 {
            bom: &[],
            big_endian: false,
        }
    );
    assert_eq!(split.lines.len(), 1);
    assert_eq!(split.lines[0].0.as_deref(), Some("//! expect: none"));
    assert!(split.body.is_empty());

    // Odd trailing byte after a UTF-16 BE header with no newline remains in body.
    let mut odd_header = u16be("//! release: 21");
    odd_header.push(0x99);
    let split = FixtureHeaderSplit::parse(&odd_header);
    assert_eq!(split.lines.len(), 1);
    assert_eq!(split.lines[0].0.as_deref(), Some("//! release: 21"));
    assert_eq!(split.body, &[0x99]);

    // Multiple UTF-16 lines mixing valid and unpaired-surrogate headers.
    let mut multi = [&[0xFF, 0xFE][..], &u16le("//! release: 21\n//! bad: ")].concat();
    multi.extend_from_slice(&0xDC00u16.to_le_bytes());
    multi.extend_from_slice(&u16le("\n//! verdict: javac 27 accept h=00\nclass A {}\n"));
    let split = FixtureHeaderSplit::parse(&multi);
    assert_eq!(split.lines.len(), 3);
    assert_eq!(split.lines[0].0.as_deref(), Some("//! release: 21\n"));
    assert_eq!(split.lines[1].0, None);
    assert_eq!(
        split.lines[2].0.as_deref(),
        Some("//! verdict: javac 27 accept h=00\n")
    );
    assert_eq!(split.body, u16le("class A {}\n").as_slice());
}

#[test]
fn source_hash_is_sensitive_to_input_header_order_and_body_line_endings() {
    let a_then_b = b"//! release: 21\n//! preview: true\nclass A {}\n";
    let b_then_a = b"//! preview: true\n//! release: 21\nclass A {}\n";
    assert_ne!(fixture_source_hash(a_then_b), fixture_source_hash(b_then_a));

    let lf_body = b"//! release: 21\nclass A {\n}\n";
    let crlf_body = b"//! release: 21\nclass A {\r\n}\r\n";
    assert_ne!(fixture_source_hash(lf_body), fixture_source_hash(crlf_body));
}

#[test]
fn stale_verdict_reports_compiler_mismatch_before_hash_mismatch_and_works_on_utf16() {
    let pins = ReferencePins::parse(
        "[javac]\nversion = \"27.0.1.1\"\n[javac.releases]\n8 = \"25.0.5\"\n\
         [kotlinc]\nversion = \"2.5.0\"\n[kotlinc.releases]\n\"2.0\" = \"2.4.21\"\n",
    )
    .unwrap();

    // When both version and hash are stale, compiler mismatch is reported first.
    let stale_both = Verdict {
        compiler: "javac".into(),
        version: "21.0.0".into(),
        accepts: true,
        source_hash: "0000000000000000".into(),
        diagnostics: Vec::new(),
    };
    let msg = pins
        .stale_verdict(
            FixtureCompiler::Javac(Some(JavaVersion(8))),
            &stale_both,
            b"class A {}\n",
        )
        .unwrap();
    assert!(
        msg.contains("javac 21.0.0") && msg.contains("javac 25.0.5"),
        "{msg}"
    );

    // UTF-16 fixture source hash matches when BOM/encoding match and fails on body change.
    let utf16_src = [&[0xFF, 0xFE][..], &u16le("//! release: 21\nclass A {}\n")].concat();
    let utf16_verdict = Verdict {
        compiler: "javac".into(),
        version: "27.0.1.1".into(),
        accepts: true,
        source_hash: fixture_source_hash(&utf16_src),
        diagnostics: Vec::new(),
    };
    assert_eq!(
        pins.stale_verdict(
            FixtureCompiler::Javac(Some(JavaVersion(21))),
            &utf16_verdict,
            &utf16_src
        ),
        None
    );
    let utf16_changed = [&[0xFF, 0xFE][..], &u16le("//! release: 21\nclass B {}\n")].concat();
    assert!(
        pins.stale_verdict(
            FixtureCompiler::Javac(Some(JavaVersion(21))),
            &utf16_verdict,
            &utf16_changed
        )
        .unwrap()
        .contains("other source text")
    );

    // Kotlin release override and default version.
    let kt_20 = FixtureCompiler::Kotlinc(Some(KotlinVersion::new(2, 0)));
    let kt_verdict = Verdict {
        compiler: "kotlinc".into(),
        version: "2.4.21".into(),
        accepts: true,
        source_hash: fixture_source_hash(b"class K\n"),
        diagnostics: Vec::new(),
    };
    assert_eq!(pins.stale_verdict(kt_20, &kt_verdict, b"class K\n"), None);
}

#[test]
fn header_encoding_round_trips_unicode_and_supplementary_chars_in_utf16() {
    let text = "//! from: pkg/日本語_😀.java\n";
    for (encoding, decode) in [
        (
            FixtureHeaderEncoding::Utf16 {
                bom: &[0xFF, 0xFE],
                big_endian: false,
            },
            u16::from_le_bytes as fn([u8; 2]) -> u16,
        ),
        (
            FixtureHeaderEncoding::Utf16 {
                bom: &[0xFE, 0xFF],
                big_endian: true,
            },
            u16::from_be_bytes as fn([u8; 2]) -> u16,
        ),
    ] {
        let encoded = encoding.encode_header(text);
        let (pairs, remainder) = encoded.as_chunks::<2>();
        assert!(remainder.is_empty());
        let units = pairs.iter().copied().map(decode);
        let decoded: String = char::decode_utf16(units)
            .collect::<Result<_, _>>()
            .expect("valid utf-16");
        assert_eq!(decoded, text);

        // Feeding BOM + encoded header + encoded body into FixtureHeaderSplit decodes identically.
        let mut full = encoding.bom().to_vec();
        full.extend_from_slice(&encoded);
        full.extend_from_slice(&encoding.encode_header("class U {}\n"));
        let split = FixtureHeaderSplit::parse(&full);
        assert_eq!(split.encoding, encoding);
        assert_eq!(split.lines.len(), 1);
        assert_eq!(split.lines[0].0.as_deref(), Some(text));
    }
}

#[test]
fn kotlin_fixture_options_accept_opt_in_feature_flags_and_plugin_prefixes() {
    for flag in [
        "-Xcontext-parameters",
        "-Xexplicit-backing-fields",
        "-Xnested-type-aliases",
        "-Xwhen-guards",
        "-Xmulti-dollar-interpolation",
        "-Xnon-local-break-continue",
        "-Xreturn-value-checker=check",
        "-Xreturn-value-checker=disable",
        "-Xnullability-annotations=@javax.annotation:ignore",
        "-P=plugin:org.jetbrains.kotlin.noarg:annotation=p.NoArg",
    ] {
        assert!(
            vlie_fixtures::kotlin_fixture_option(&[flag]).is_some(),
            "expected Kotlin fixture option: {flag:?}"
        );
    }
    for rejected in [
        "-Xunknown-experimental-flag",
        "-source",
        "-target",
        "--release",
        "-proc:none",
    ] {
        assert!(
            vlie_fixtures::kotlin_fixture_option(&[rejected]).is_none(),
            "unexpected Kotlin fixture option: {rejected:?}"
        );
    }
}
