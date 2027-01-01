// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group P: document symbols, completion and diagnostics on copies of a file
//! with a syntax error before a member select (REQ-3965).
//!
//! Each copy is opened as a new document that exists only in the editor,
//! beside the file it copies, so the clone on disk never changes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Doc, at_position, diagnostics_after, position_of};
use crate::servers::Plan;
use crate::servers::catalog::{self, Spec};
use vlie_bench_harness::judge::{failed, judge_from, satisfies};
use vlie_bench_harness::outcome::Outcome;
use crate::servers::session::{REQUEST_TIMEOUT, Session, seconds};
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};

/// How long P waits for a server to report a break in a copy. A server that
/// never does would idle a run for the 60 s a request may take at every
/// sample.
const REPORT_LIMIT: Duration = Duration::from_secs(15);

/// The two syntax errors each file is copied with.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Break {
    /// The first method's closing brace removed.
    Brace,
    /// A statement's semicolon removed, before the member select.
    Semicolon,
}

impl Break {
    fn name(self) -> &'static str {
        match self {
            Break::Brace => "missing brace",
            Break::Semicolon => "missing semicolon",
        }
    }
}

/// A file whose copies P1 opens: its text, the names it declares and a
/// member select after both syntax errors.
struct Case {
    file: PathBuf,
    text: String,
    symbols: Expected,
    member: Site,
}

pub(super) fn run(session: &mut Session<'_>, plan: &Plan) {
    let Some(spec) = catalog::find("P1") else {
        return;
    };
    let cases = cases(session, plan.positions);
    for round in 0..plan.rounds {
        for case in &cases {
            for kind in [Break::Brace, Break::Semicolon] {
                broken_copy(session, spec, case, kind, round);
            }
        }
    }
}

/// Up to `count` files with a member select after the first method's end,
/// one member select per file, in the position rule's order.
fn cases(session: &Session<'_>, count: usize) -> Vec<Case> {
    let symbols: BTreeMap<PathBuf, Expected> = session
        .facts
        .positions(Category::SourceFile, usize::MAX)
        .into_iter()
        .map(|s| (s.file, s.expected))
        .collect();
    // Each file's text and the line of its first method's closing brace.
    let mut braces: BTreeMap<PathBuf, Option<(String, u32)>> = BTreeMap::new();
    let mut cases: Vec<Case> = Vec::new();
    for member in session.facts.positions(Category::MemberSelect, usize::MAX) {
        if cases.len() >= count {
            break;
        }
        if cases.iter().any(|c| c.file == member.file) {
            continue;
        }
        let Some(symbols) = symbols.get(&member.file) else {
            continue;
        };
        let brace = braces.entry(member.file.clone()).or_insert_with(|| {
            let text = std::fs::read_to_string(&member.file).ok()?;
            let line = position_of(&text, first_method_close(&text)?).0;
            Some((text, line))
        });
        let Some((text, brace_line)) = brace else {
            continue;
        };
        if member.position.0 <= *brace_line {
            continue;
        }
        let at = super::offset(text, member.position);
        if semicolon_before(text, at).is_some() {
            cases.push(Case {
                file: member.file.clone(),
                text: text.clone(),
                symbols: symbols.clone(),
                member,
            });
        }
    }
    cases
}

/// One byte of code, outside comments and literals, with the brace depth
/// before it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Code {
    at: usize,
    byte: u8,
    depth: u32,
}

/// Every byte of Java `text` outside comments, string and character
/// literals and text blocks.
fn code(text: &str) -> Vec<Code> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            i += rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            i += 2 + find(&rest[2..], b"*/").map_or(rest.len() - 2, |end| end + 2);
        } else if rest.starts_with(b"\"\"\"") {
            i += 3 + literal_end(&rest[3..], b"\"\"\"");
        } else if rest[0] == b'"' || rest[0] == b'\'' {
            i += 1 + literal_end(&rest[1..], &rest[..1]);
        } else {
            out.push(Code {
                at: i,
                byte: rest[0],
                depth,
            });
            match rest[0] {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The length of a literal's body and its closing `quote`, skipping
/// escapes; the rest of `bytes` when it never closes.
fn literal_end(bytes: &[u8], quote: &[u8]) -> usize {
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i..].starts_with(quote) {
            return i + quote.len();
        } else if bytes[i] == b'\n' && quote.len() == 1 {
            return i;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

/// Whether the code of a class body between two members, before a `{`,
/// declares a method or constructor rather than a type, an initializer or
/// a field.
fn is_method_header(header: &str) -> bool {
    let words = header.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'));
    header.contains('(')
        && !header.contains('=')
        && !words
            .into_iter()
            .any(|w| ["class", "interface", "enum", "record", "new"].contains(&w))
}

/// The offset of the closing brace of the top-level type's first method.
fn first_method_close(text: &str) -> Option<usize> {
    let code = code(text);
    let mut header = String::new();
    for (i, c) in code.iter().enumerate() {
        match (c.byte, c.depth) {
            (b'{', 1) if is_method_header(&header) => {
                return code[i + 1..]
                    .iter()
                    .find(|close| close.byte == b'}' && close.depth == 2)
                    .map(|close| close.at);
            }
            (b'{' | b';', 1) | (b'}', 2) => header.clear(),
            (byte, 1) => header.push(byte as char),
            _ => {}
        }
    }
    None
}

/// The offset of the last semicolon inside a method body on a line before
/// the one `limit` is on.
fn semicolon_before(text: &str, limit: usize) -> Option<usize> {
    let line = position_of(text, limit).0;
    code(text)
        .into_iter()
        .filter(|c| c.byte == b';' && c.depth >= 2 && c.at < limit)
        .rfind(|c| position_of(text, c.at).0 < line)
        .map(|c| c.at)
}

/// `text` with `kind`'s byte removed, before the member select at offset
/// `member`, and the 0-based line an error for it may start from: the line
/// the byte was on, except for a brace, whose error a parser reports where it
/// expected the brace, at the end of the token before it.
fn broken(text: &str, kind: Break, member: usize) -> Option<(String, u32)> {
    let at = match kind {
        Break::Brace => first_method_close(text)?,
        Break::Semicolon => semicolon_before(text, member)?,
    };
    let line = position_of(text, at).0;
    if line >= position_of(text, member).0 {
        return None;
    }
    let reported_from = match kind {
        Break::Brace => text[..at]
            .trim_end()
            .len()
            .checked_sub(1)
            .map_or(line, |last| position_of(text, last).0),
        Break::Semicolon => line,
    };
    let mut copy = text.to_string();
    copy.remove(at);
    Some((copy, reported_from))
}

/// Whether an error (severity 1) in a diagnostic answer ends on `line` or
/// after it: a missing brace is reported where the parser expected it or
/// wherever it runs out of text to close it with.
fn error_at_or_after(answer: &Value, line: u32) -> bool {
    let list = answer
        .as_array()
        .or_else(|| answer.get("items").and_then(Value::as_array))
        .or_else(|| answer.get("diagnostics").and_then(Value::as_array));
    list.into_iter().flatten().any(|d| {
        d["severity"].as_u64() == Some(1)
            && d.pointer("/range/end/line")
                .and_then(Value::as_u64)
                .is_some_and(|end| end >= u64::from(line))
    })
}

/// The copy's path: beside the original, named for the error it holds.
fn copy_path(file: &Path, kind: Break) -> PathBuf {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let suffix = match kind {
        Break::Brace => "Brace",
        Break::Semicolon => "Semicolon",
    };
    file.with_file_name(format!("{stem}VlieBench{suffix}.java"))
}

fn broken_copy(session: &mut Session<'_>, spec: &Spec, case: &Case, kind: Break, round: usize) {
    let figures = ["symbols", "completion", "diagnostics"].map(|f| format!("{f}, {}", kind.name()));
    let all = |session: &mut Session<'_>, sample: (Outcome, Option<f64>)| {
        for figure in &figures {
            session.record(spec, figure, round, sample);
        }
    };
    let member = super::offset(&case.text, case.member.position);
    let Some((text, line)) = broken(&case.text, kind, member) else {
        return all(session, (Outcome::NoSite, None));
    };
    let path = copy_path(&case.file, kind);
    let (doc, opened) = match Doc::open_unsaved(session, &path, &text) {
        Ok(opened) => opened,
        Err(e) => return all(session, failed(&e)),
    };
    // Both are on their way before either answer is waited for, and neither
    // to a server that doesn't offer it (REQ-3945).
    let symbols = session.offers("documentSymbolProvider").then(|| {
        session.client.send_request(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": doc.uri}}),
        )
    });
    let completion = session.offers("completionProvider").then(|| {
        session.client.send_request(
            "textDocument/completion",
            at_position(&doc.uri, case.member.position),
        )
    });
    let mut wait = |sent: Option<anyhow::Result<i64>>, method: &str, expected: &Expected| {
        let Some(sent) = sent else {
            return (Outcome::NotOffered, None);
        };
        let response = sent.and_then(|id| session.client.wait_response(id, REQUEST_TIMEOUT));
        judge_from(response, opened, |a| satisfies(method, expected, a))
    };
    let symbols = wait(symbols, "textDocument/documentSymbol", &case.symbols);
    let completion = wait(completion, "textDocument/completion", &case.member.expected);
    // The first answer that carries the expected error, not the first with
    // any: a server may report the copy's other errors, such as a public
    // type that doesn't match its file name, before it reports the break.
    let reports_the_break = |a: &Value| match kind {
        Break::Brace => error_at_or_after(a, line),
        Break::Semicolon => check::error_on_line(a, line),
    };
    let diagnostics =
        match diagnostics_after(session, &doc.uri, opened, REPORT_LIMIT, reports_the_break) {
            Ok((at, _)) => (Outcome::Passed, Some(seconds(at, opened))),
            Err(outcome) => (outcome, None),
        };
    let _ = session.client.close(&doc.uri);
    let [symbols_figure, completion_figure, diagnostics_figure] = &figures;
    session.record(spec, symbols_figure, round, symbols);
    session.record(spec, completion_figure, round, completion);
    session.record(spec, diagnostics_figure, round, diagnostics);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "package p;\n\
        // a { brace in a comment\n\
        class A {\n\
        \x20   String s = \"{\";\n\
        \x20   int f(int x) {\n\
        \x20       if (x > 0) { return 1; }\n\
        \x20       return x;\n\
        \x20   }\n\
        \x20   void g() {\n\
        \x20       int y = 2;\n\
        \x20       s.length();\n\
        \x20   }\n\
        }\n";

    /// REQ-3945: each figure is read from a request the server offers.
    #[test]
    fn a_request_a_server_does_not_offer_is_not_sent_for_a_broken_copy() {
        use crate::servers::session::tests::Fixture;
        let fixture = Fixture::new(&[("A.java", SOURCE)], &[]);
        let offered = json!({"diagnosticProvider": {}});
        let mut session = fixture.session(offered, |request| {
            let asked = request["method"] == "textDocument/diagnostic";
            let error = |line: u32| {
                json!({"severity": 1, "range": {
                "start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}}})
            };
            asked.then(|| Ok(json!({"items": [error(6), error(9)]})))
        });
        let case = Case {
            file: fixture.dir.path().join("A.java"),
            text: SOURCE.to_string(),
            symbols: Expected::Symbols(vec!["A".to_string()]),
            member: Site {
                file: fixture.dir.path().join("A.java"),
                position: position_of(SOURCE, member()),
                expected: Expected::Label("length".to_string()),
            },
        };
        let spec = catalog::find("P1").unwrap();
        broken_copy(&mut session, spec, &case, Break::Semicolon, 0);
        let mut outcomes = session.outcomes("P1");
        outcomes.sort();
        assert_eq!(outcomes, [Outcome::Passed, Outcome::NotOffered]);
    }

    fn member() -> usize {
        SOURCE.find("length").unwrap()
    }

    #[test]
    fn the_brace_copy_drops_the_first_methods_closing_brace() {
        let (copy, line) = broken(SOURCE, Break::Brace, member()).unwrap();
        // The brace is on line 7; the token before it ends line 6, where a
        // parser expecting the brace reports.
        assert_eq!(line, 6);
        assert_eq!(copy.lines().nth(7), Some("    "));
        assert_eq!(copy.len(), SOURCE.len() - 1);
        assert_eq!(copy.matches('}').count() + 1, SOURCE.matches('}').count());
    }

    #[test]
    fn the_semicolon_copy_drops_the_last_statements_semicolon_before_the_member() {
        let (copy, line) = broken(SOURCE, Break::Semicolon, member()).unwrap();
        assert_eq!(line, 9);
        assert_eq!(copy.lines().nth(9), Some("        int y = 2"));
    }

    #[test]
    fn a_field_with_a_brace_in_its_string_is_no_method() {
        assert_eq!(
            first_method_close(SOURCE).map(|at| position_of(SOURCE, at)),
            Some(vlie_bench_harness::facts::schema::Pos(7, 4))
        );
        assert!(!is_method_header(" class B "));
        assert!(!is_method_header(" Runnable r = () -> "));
        assert!(is_method_header(" @Override public void run() throws X "));
    }

    #[test]
    fn a_missing_brace_passes_on_an_error_at_or_after_its_line() {
        let error = |line: u32| {
            json!([{"severity": 1, "range": {"start": {"line": line, "character": 0},
                "end": {"line": line, "character": 1}}}])
        };
        assert!(error_at_or_after(&error(12), 7));
        assert!(!error_at_or_after(&error(3), 7));
    }
}
