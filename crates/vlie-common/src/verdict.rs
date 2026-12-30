// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A fixture's recorded compiler verdict: its header grammar and the hash
//! that tells whether it was captured from the current compiler inputs.

use crate::ContentHash;

/// A reference compiler's recorded verdict on one fixture, the value of its
/// `//! verdict:` header line (ADR-0401).
///
/// The line reads `<compiler> <version> accept|reject h=<hash>` followed by
/// one entry per diagnostic, `<key>[(<fragment>,<kind>)]@<line>:<column>`,
/// where the position is one-based in the whole fixture and `-` stands for an
/// absent fragment or kind:
///
/// ```text
/// //! verdict: javac 25.0.5 reject h=0123456789abcdef compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@1:30
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The compiler, such as `javac`.
    pub compiler: String,
    /// The compiler's version, such as `25.0.5`.
    pub version: String,
    /// Whether the compiler reported no error.
    pub accepts: bool,
    /// [`fixture_source_hash`] of the fixture the verdict was captured on.
    pub source_hash: String,
    /// Each error and default-on warning the compiler reported, in position
    /// order.
    pub diagnostics: Vec<VerdictDiagnostic>,
}

/// One diagnostic of a recorded verdict.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VerdictDiagnostic {
    /// The one-based fixture line.
    pub line: usize,
    /// The one-based column, as the compiler counts it.
    pub column: usize,
    /// The full compiler key, such as `compiler.err.prob.found.req`.
    pub key: String,
    /// The first message fragment among the arguments, such as
    /// `compiler.misc.inconvertible.types`.
    pub fragment: Option<String>,
    /// The symbol kind of the first argument, such as `kindname.variable`.
    pub kind: Option<String>,
}

impl Verdict {
    /// The header value this verdict is written as, after `//! verdict: `.
    pub fn render(&self) -> String {
        let mut out = format!(
            "{} {} {} h={}",
            self.compiler,
            self.version,
            if self.accepts { "accept" } else { "reject" },
            self.source_hash
        );
        for d in &self.diagnostics {
            out.push(' ');
            out.push_str(&d.key);
            if d.fragment.is_some() || d.kind.is_some() {
                out.push_str(&format!(
                    "({},{})",
                    d.fragment.as_deref().unwrap_or("-"),
                    d.kind.as_deref().unwrap_or("-")
                ));
            }
            out.push_str(&format!("@{}:{}", d.line, d.column));
        }
        out
    }

    /// Parses a header value written by [`Verdict::render`].
    pub fn parse(value: &str) -> Result<Self, String> {
        let mut words = value.split_whitespace();
        let mut next = |what: &str| {
            words
                .next()
                .map(str::to_string)
                .ok_or_else(|| format!("a verdict needs {what}, found {value:?}"))
        };
        let compiler = next("a compiler")?;
        let version = next("a version")?;
        let accepts = match next("`accept` or `reject`")?.as_str() {
            "accept" => true,
            "reject" => false,
            other => return Err(format!("expected `accept` or `reject`, found {other:?}")),
        };
        let source_hash = next("a source hash")?
            .strip_prefix("h=")
            .map(str::to_string)
            .ok_or_else(|| format!("a verdict's fourth word is `h=<hash>`, in {value:?}"))?;
        let mut diagnostics = Vec::new();
        for entry in words {
            diagnostics.push(parse_entry(entry)?);
        }
        Ok(Verdict {
            compiler,
            version,
            accepts,
            source_hash,
            diagnostics,
        })
    }
}

fn parse_entry(entry: &str) -> Result<VerdictDiagnostic, String> {
    let malformed =
        || format!("expected `<key>[(<fragment>,<kind>)]@<line>:<column>`, found {entry:?}");
    let (head, position) = entry.rsplit_once('@').ok_or_else(malformed)?;
    let (line, column) = position.split_once(':').ok_or_else(malformed)?;
    let line = line.parse().map_err(|_| malformed())?;
    let column = column.parse().map_err(|_| malformed())?;
    let (key, fragment, kind) = match head.split_once('(') {
        None => (head.to_string(), None, None),
        Some((key, rest)) => {
            let inner = rest.strip_suffix(')').ok_or_else(malformed)?;
            let (fragment, kind) = inner.split_once(',').ok_or_else(malformed)?;
            let present = |s: &str| (s != "-").then(|| s.to_string());
            (key.to_string(), present(fragment), present(kind))
        }
    };
    Ok(VerdictDiagnostic {
        line,
        column,
        key,
        fragment,
        kind,
    })
}

/// The header keys whose lines change how the reference compiler runs on a
/// fixture, so a verdict captured before one of them changed is stale.
const VERDICT_INPUT_KEYS: [&str; 11] = [
    "release",
    "source",
    "preview",
    "xlint",
    "options",
    "module-options",
    "kotlin-module-name",
    "module-source-path",
    "class-output",
    "processors",
    "api-version",
];

/// Whether a fixture's compiler option is consumed by Kotlin. The header
/// parser separately validates signed language-feature names.
pub fn is_kotlin_fixture_option(word: &str) -> bool {
    word.starts_with("-XXLanguage:")
        || crate::KotlinFeatures::opt_in(word).is_some()
        || matches!(
            word,
            "-Wextra" | "-Xuse-fir-experimental-checkers" | "-Xreport-all-warnings"
        )
        || word.starts_with("-Xreturn-value-checker=")
        || word.starts_with("-opt-in=")
        || word.starts_with("-Xopt-in=")
        || word.starts_with("-Xjsr305=")
        || word.starts_with("-Xjsr305-annotations=")
        || word.starts_with("-Xjspecify-annotations=")
        || word.starts_with("-Xnullability-annotations=")
        // The assignment compiler plugin's annotations, as `-P` takes them.
        || word == "-P"
        || word.starts_with("plugin:org.jetbrains.kotlin.assignment:annotation=")
        || word.starts_with("-P=plugin:")
}

/// The key and value of a fixture's `//! <key>: <value>` header line, both
/// trimmed, or `None` for any other line.
///
/// Everything that reads a header goes through this, so a spelling one reader
/// accepts means the same to the compiler run, the verdict's hash and the
/// harness.
pub fn fixture_header_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.strip_prefix("//!")?.split_once(':')?;
    Some((key.trim(), value.trim()))
}

const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];
const UTF16_LE_HEADER: &[u8] = &[b'/', 0, b'/', 0, b'!', 0];
const UTF16_BE_HEADER: &[u8] = &[0, b'/', 0, b'/', 0, b'!'];

/// How a fixture's leading `//!` header lines are encoded on disk.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FixtureHeaderEncoding {
    /// One byte per ASCII character, no BOM (UTF-8, US-ASCII, ISO-8859-*,
    /// windows-125*, Shift_JIS, etc.).
    Ascii,
    /// UTF-16 with an optional byte order mark.
    Utf16 {
        bom: &'static [u8],
        big_endian: bool,
    },
}

impl FixtureHeaderEncoding {
    /// The leading byte order mark, if any.
    pub fn bom(self) -> &'static [u8] {
        match self {
            Self::Ascii => &[],
            Self::Utf16 { bom, .. } => bom,
        }
    }

    /// Encode header `text` in this encoding, without the byte order mark.
    pub fn encode_header(self, text: &str) -> Vec<u8> {
        match self {
            Self::Ascii => text.as_bytes().to_vec(),
            Self::Utf16 {
                big_endian: true, ..
            } => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            Self::Utf16 {
                big_endian: false, ..
            } => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        }
    }
}

/// A fixture's leading `//!` header lines split from its raw body bytes,
/// supporting both ASCII-compatible and UTF-16 fixtures.
#[derive(Debug, PartialEq, Eq)]
pub struct FixtureHeaderSplit<'a> {
    /// How the header lines are encoded on disk.
    pub encoding: FixtureHeaderEncoding,
    /// Each leading `//!` header line as decoded UTF-8 (or `None` if the line
    /// contains invalid encoding units) paired with its raw slice in `source`.
    pub lines: Vec<(Option<String>, &'a [u8])>,
    /// The raw bytes of the fixture after the leading `//!` header run.
    pub body: &'a [u8],
}

impl<'a> FixtureHeaderSplit<'a> {
    /// Split `source` into its leading `//!` header lines and its raw body
    /// bytes.
    pub fn parse(source: &'a [u8]) -> Self {
        let encoding = if source.starts_with(UTF16_LE_BOM)
            && source[UTF16_LE_BOM.len()..].starts_with(UTF16_LE_HEADER)
        {
            FixtureHeaderEncoding::Utf16 {
                bom: UTF16_LE_BOM,
                big_endian: false,
            }
        } else if source.starts_with(UTF16_BE_BOM)
            && source[UTF16_BE_BOM.len()..].starts_with(UTF16_BE_HEADER)
        {
            FixtureHeaderEncoding::Utf16 {
                bom: UTF16_BE_BOM,
                big_endian: true,
            }
        } else if source.starts_with(UTF16_BE_HEADER) {
            FixtureHeaderEncoding::Utf16 {
                bom: &[],
                big_endian: true,
            }
        } else if source.starts_with(UTF16_LE_HEADER) {
            FixtureHeaderEncoding::Utf16 {
                bom: &[],
                big_endian: false,
            }
        } else {
            FixtureHeaderEncoding::Ascii
        };

        let mut lines = Vec::new();
        let mut body_start = encoding.bom().len();
        match encoding {
            FixtureHeaderEncoding::Ascii => {
                for line in source
                    .split_inclusive(|&b| b == b'\n')
                    .take_while(|line| line.starts_with(b"//!"))
                {
                    body_start += line.len();
                    let text = std::str::from_utf8(line).ok().map(str::to_string);
                    lines.push((text, line));
                }
            }
            FixtureHeaderEncoding::Utf16 { big_endian, .. } => {
                let prefix = if big_endian {
                    UTF16_BE_HEADER
                } else {
                    UTF16_LE_HEADER
                };
                let read_unit = |pair: [u8; 2]| {
                    if big_endian {
                        u16::from_be_bytes(pair)
                    } else {
                        u16::from_le_bytes(pair)
                    }
                };
                while source[body_start..].starts_with(prefix) {
                    let line_start = body_start;
                    let mut units = Vec::new();
                    while body_start + 2 <= source.len() {
                        let unit = read_unit([source[body_start], source[body_start + 1]]);
                        body_start += 2;
                        units.push(unit);
                        if unit == u16::from(b'\n') {
                            break;
                        }
                    }
                    let text: Option<String> =
                        char::decode_utf16(units).collect::<Result<_, _>>().ok();
                    lines.push((text, &source[line_start..body_start]));
                }
            }
        }

        Self {
            encoding,
            lines,
            body: &source[body_start..],
        }
    }
}

/// The hash a verdict records of the fixture it was captured on: the first 8
/// bytes, in hex, of the xxh3-128 hash of the header lines that change how
/// the compiler runs (`release:`, `source:`, `preview:`, `xlint:`,
/// `options:`, `module-options:`, `kotlin-module-name:`, `module-source-path:`
/// `class-output:` and `processors:`, plus `language-version:` for explicitly configured
/// mixed JVM fixtures),
/// in order, followed by the text after the leading run of `//!` header
/// lines. Rewriting any other header line, such as the verdict itself, leaves
/// it unchanged; a fixture with no input line hashes its body alone.
///
/// It hashes the fixture's bytes, so a fixture whose body is no UTF-8, such
/// as one holding a byte its encoding can't map, gets a hash of its own for
/// each byte (ADR-0546); for UTF-8 the bytes are the text's.
pub fn fixture_source_hash(source: &[u8]) -> String {
    let split = FixtureHeaderSplit::parse(source);
    let mut hashed: Vec<u8> = Vec::new();
    hashed.extend_from_slice(split.encoding.bom());
    let mixed = split
        .lines
        .iter()
        .filter_map(|(text, _)| text.as_deref().and_then(fixture_header_line))
        .any(|(key, _)| key == "kotlin-module-name");
    for (text, raw) in &split.lines {
        let is_input = text
            .as_deref()
            .and_then(fixture_header_line)
            .is_some_and(|(key, _)| {
                VERDICT_INPUT_KEYS.contains(&key) || mixed && key == "language-version"
            });
        if is_input {
            hashed.extend_from_slice(raw);
        }
    }
    hashed.extend_from_slice(split.body);
    ContentHash::of_bytes(&hashed).as_bytes()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Resolves javac's one-based, tab-expanded UTF-16 column to a byte offset
/// in the line. Tabs advance to the next eight-column stop, as in javac's
/// DiagnosticSource.getColumnNumber. The result is a UTF-8 character boundary.
pub fn javac_column_offset(line: &str, javac_column: usize) -> usize {
    let mut column = 1;
    for (offset, c) in line.char_indices() {
        if column >= javac_column {
            return offset;
        }
        column = if c == '\t' {
            (column - 1) / 8 * 8 + 9
        } else {
            column + c.len_utf16()
        };
    }
    line.len()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn mixed_verdict_hash_tracks_kotlin_language_version() {
        let source = |version| {
            format!("//! kotlin-module-name: core\n//! language-version: {version}\nclass A {{}}\n")
        };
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
            UTF16_LE_BOM,
            &u16le("//! options: -encoding UTF-16\n//! verdict: javac 25.0.5 accept h=00\nclass A {}\n"),
        ]
        .concat();
        let with_le_bom_no_verdict = [
            UTF16_LE_BOM,
            &u16le("//! options: -encoding UTF-16\nclass A {}\n"),
        ]
        .concat();
        assert_eq!(
            fixture_source_hash(&with_le_bom),
            fixture_source_hash(&with_le_bom_no_verdict)
        );

        let with_be_bom = [
            UTF16_BE_BOM,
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
