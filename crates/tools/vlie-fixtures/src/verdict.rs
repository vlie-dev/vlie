// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A fixture's recorded compiler verdict: its header grammar and the hash
//! that tells whether it was captured from the current compiler inputs.

use std::fmt::Write as _;

use vlie_core::ContentHash;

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
                let _ = write!(
                    out,
                    "({},{})",
                    d.fragment.as_deref().unwrap_or("-"),
                    d.kind.as_deref().unwrap_or("-")
                );
            }
            let _ = write!(out, "@{}:{}", d.line, d.column);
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
            .filter(|hash| !hash.is_empty())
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
    if line.is_empty()
        || column.is_empty()
        || !line.bytes().all(|b| b.is_ascii_digit())
        || !column.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(malformed());
    }
    let line = line.parse().map_err(|_| malformed())?;
    let column = column.parse().map_err(|_| malformed())?;
    let (key, fragment, kind) = match head.split_once('(') {
        None => (head.to_string(), None, None),
        Some((key, rest)) => {
            let inner = rest.strip_suffix(')').ok_or_else(malformed)?;
            let (fragment, kind) = inner.split_once(',').ok_or_else(malformed)?;
            if fragment.is_empty() || kind.is_empty() || kind.contains(',') {
                return Err(malformed());
            }
            let present = |s: &str| (s != "-").then(|| s.to_string());
            (key.to_string(), present(fragment), present(kind))
        }
    };
    if key.is_empty() {
        return Err(malformed());
    }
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
const VERDICT_INPUT_KEYS: [&str; 13] = [
    "release",
    "source",
    "preview",
    "language-version",
    "xlint",
    "options",
    "module-options",
    "kotlin-module-name",
    "module-source-path",
    "class-output",
    "processors",
    "api-version",
    "kotlin-compiler",
];

/// Reads the initial Kotlin-only argument in a mixed fixture option list,
/// returning the argument and the number of source words it consumes.
///
/// Both the header reader and compiler recorder use kotlinc's argument
/// splitting, so a separate value cannot become a javac operand.
pub fn kotlin_fixture_option<'a>(
    words: &'a [&str],
) -> Option<(vlie_core::KotlincArgument<'a>, usize)> {
    let argument = vlie_core::kotlinc_arguments(words).next()?;
    let flag = argument.flag;
    let kotlin_only = vlie_core::KOTLIN_FEATURES
        .iter()
        .any(|f| f.opt_in_flag == Some(flag))
        || matches!(
            flag,
            "-XXLanguage"
                | "-progressive"
                | "-Wextra"
                | "-Xuse-fir-experimental-checkers"
                | "-Xreport-all-warnings"
                | "-Xreturn-value-checker"
                | "-opt-in"
                | "-Xopt-in"
                | "-Xjsr305"
                | "-Xjsr305-annotations"
                | "-Xjspecify-annotations"
                | "-Xnullability-annotations"
                | "-P"
        );
    if !kotlin_only {
        return None;
    }
    let split_value = words[0] == flag && argument.value.is_some();
    Some((argument, if split_value { 2 } else { 1 }))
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
/// `language-version:`, `options:`, `module-options:`, `kotlin-module-name:`,
/// `module-source-path:`, `class-output:`, `processors:`, `api-version:` and
/// `kotlin-compiler:`), in order, followed by the text after the leading run of `//!` header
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
    for (text, raw) in &split.lines {
        let is_input = text
            .as_deref()
            .and_then(fixture_header_line)
            .is_some_and(|(key, _)| VERDICT_INPUT_KEYS.contains(&key));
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
