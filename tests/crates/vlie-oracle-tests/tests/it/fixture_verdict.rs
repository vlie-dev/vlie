// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use vlie_fixtures::{Verdict, VerdictDiagnostic, fixture_source_hash, javac_column_offset};

    #[test]
    fn javac_columns_count_tabs_at_successive_tab_stops() {
        assert_eq!(javac_column_offset("é\t中\tx", 17), "é\t中\t".len());
        assert_eq!(javac_column_offset("é\t中\tx", 9), "é\t".len());
        assert_eq!(javac_column_offset("é\t中\tx", 18), "é\t中\tx".len());
    }

    #[test]
    fn javac_columns_resolve_supplementary_characters() {
        for (prefix, column) in [
            ("/*😀*/\tint ", 13),
            ("f(\"😀😀\", ", 11),
            ("\tf(\"😀😀\", ", 19),
            ("123456😀\t", 17),
        ] {
            let line = format!("{prefix}y");
            assert_eq!(javac_column_offset(&line, column), prefix.len());
            assert_eq!(javac_column_offset(&line, column + 1), line.len());
        }
    }

    #[test]
    fn a_verdict_renders_and_parses_back() {
        let verdict = Verdict {
            compiler: "javac".into(),
            version: "25.0.5".into(),
            accepts: false,
            source_hash: "0123456789abcdef".into(),
            diagnostics: vec![
                VerdictDiagnostic {
                    line: 1,
                    column: 30,
                    key: "compiler.err.prob.found.req".into(),
                    fragment: Some("compiler.misc.inconvertible.types".into()),
                    kind: None,
                },
                VerdictDiagnostic {
                    line: 3,
                    column: 5,
                    key: "compiler.warn.possible.loss.of.precision".into(),
                    fragment: None,
                    kind: None,
                },
            ],
        };
        let line = verdict.render();
        assert_eq!(
            line,
            "javac 25.0.5 reject h=0123456789abcdef compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@1:30 compiler.warn.possible.loss.of.precision@3:5"
        );
        assert_eq!(Verdict::parse(&line), Ok(verdict));
    }

    #[test]
    fn malformed_verdicts_are_rejected() {
        for value in [
            "javac",
            "javac 25.0.5 maybe h=00",
            "javac 25.0.5 accept 00",
            "javac 25.0.5 reject h=00 compiler.err.x",
            "javac 25.0.5 reject h=00 compiler.err.x(a)@1:2",
        ] {
            assert!(Verdict::parse(value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn the_source_hash_ignores_the_header() {
        let body = "class A {}\n";
        assert_eq!(
            fixture_source_hash(body.as_bytes()),
            fixture_source_hash(format!("//! verdict: javac 25 accept h=00\n{body}").as_bytes())
        );
        assert_ne!(
            fixture_source_hash(body.as_bytes()),
            fixture_source_hash(b"class B {}\n")
        );
    }

    /// ADR-0546: two bodies that differ in one byte no encoding maps, which
    /// decode to the same text, hash apart.
    #[test]
    fn the_source_hash_covers_bytes_that_are_no_utf8() {
        assert_ne!(
            fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xff\n}\n"),
            fixture_source_hash(b"//! options: -encoding UTF-8\nclass A { // \xfe\n}\n")
        );
    }

    #[test]
    fn the_source_hash_covers_the_compiler_input_header_lines() {
        let body = "class A {}\n";
        for input in [
            "//! release: 8\n",
            "//! preview: true\n",
            "//! xlint: all\n",
            "//! options: --add-modules m\n",
            "//! module-source-path: none\n",
            "//! class-output: none\n",
            "//! source: 8\n",
            "//! processors: lombok\n",
            "//! module-options: :app -nowarn\n",
            "//! kotlin-module-name: core-lib\n",
            "//! kotlin-compiler: 2.4.20\n",
        ] {
            assert_ne!(
                fixture_source_hash(body.as_bytes()),
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                "{input:?}"
            );
            assert_eq!(
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                fixture_source_hash(
                    format!("//! expect: none\n{input}//! tests: J1\n{body}").as_bytes()
                ),
                "{input:?}"
            );
            assert_eq!(
                fixture_source_hash(format!("{input}{body}").as_bytes()),
                fixture_source_hash(format!("{input}//! from: A.java\n{body}").as_bytes()),
                "{input:?}"
            );
        }
    }

    #[test]
    fn verdict_hash_tracks_kotlin_language_version() {
        let source = |version| format!("//! language-version: {version}\nclass A {{}}\n");
        assert_ne!(
            fixture_source_hash(source("2.2").as_bytes()),
            fixture_source_hash(source("2.4").as_bytes())
        );
    }

    #[test]
    fn editing_a_compiler_input_line_changes_the_source_hash() {
        for (before, after) in [
            ("//! source: 8\n", "//! source: 9\n"),
            ("//! processors: lombok\n", "//! processors: other\n"),
            (
                "//! module-options: :app -nowarn\n",
                "//! module-options: :app -Werror\n",
            ),
        ] {
            assert_ne!(
                fixture_source_hash(format!("{before}class A {{}}\n").as_bytes()),
                fixture_source_hash(format!("{after}class A {{}}\n").as_bytes()),
                "{before:?}"
            );
        }
        assert_eq!(
            fixture_source_hash(b"//! from: A.java\nclass A {}\n"),
            fixture_source_hash(b"//! from: B.java\nclass A {}\n")
        );
    }

    /// The header parser trims a key, so every spelling it accepts is hashed.
    #[test]
    fn the_source_hash_reads_a_key_however_it_is_spaced() {
        for line in ["//!source: 8\n", "//!  source : 8\n"] {
            assert_ne!(
                fixture_source_hash(b"class A {}\n"),
                fixture_source_hash(format!("{line}class A {{}}\n").as_bytes()),
                "{line:?}"
            );
        }
    }

    #[test]
    fn utf16_fixture_headers_split_and_hash_across_bom_and_verdict_updates() {
        let u16be = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_be_bytes).collect() };
        let u16le = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };

        let with_le_bom = [
            &[0xFF, 0xFE][..],
            &u16le("//! options: -encoding UTF-16\n//! verdict: javac 25.0.5 accept h=00\nclass A {}\n"),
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

        let odd_body_1 = [without_bom.as_slice(), b"\x42"].concat();
        let odd_body_2 = [without_bom.as_slice(), b"\x43"].concat();
        assert_ne!(
            fixture_source_hash(&odd_body_1),
            fixture_source_hash(&odd_body_2)
        );
    }
}
