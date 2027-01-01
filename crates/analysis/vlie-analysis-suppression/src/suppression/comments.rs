// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Suppression comments: `// noinspection`, same-line markers and Checkstyle
//! ranges (SPC-0240).

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::SuppressionTool;
use vlie_parse_queries::SyntaxToken;

use super::{Suppression, SuppressionSource};

/// What the word a marker comment starts with asks for.
#[derive(Copy, Clone)]
enum Marker {
    /// Silence the names listed after it, or all of the tool's, on its line.
    Line(SuppressionTool),
    /// Silence the lines from this one on.
    CheckstyleOff,
    /// End the open range before this line.
    CheckstyleOn,
}

const MARKERS: [(&str, Marker); 7] = [
    ("NOPMD", Marker::Line(SuppressionTool::Pmd)),
    ("NOSONAR", Marker::Line(SuppressionTool::Sonar)),
    ("nosemgrep", Marker::Line(SuppressionTool::Semgrep)),
    ("skipcq", Marker::Line(SuppressionTool::DeepSource)),
    ("vlie:ignore", Marker::Line(SuppressionTool::Vlie)),
    ("CHECKSTYLE:OFF", Marker::CheckstyleOff),
    ("CHECKSTYLE:ON", Marker::CheckstyleOn),
];

/// Reads the line comments of one file, in source order. The caller gives
/// it comment tokens alone, so a literal or a block comment that holds the
/// text of a marker is none.
pub(super) struct Comments<'a> {
    text: &'a str,
    /// Where the line of the open `CHECKSTYLE:OFF` starts.
    checkstyle_off: Option<usize>,
    found: Vec<Suppression>,
}

impl<'a> Comments<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            text,
            checkstyle_off: None,
            found: Vec::new(),
        }
    }

    /// Read `comment`, the next line comment of the file.
    pub(super) fn visit(&mut self, comment: &SyntaxToken) {
        let Some(body) = comment.text().strip_prefix("//").map(str::trim_start) else {
            return;
        };
        let line = Line::around(self.text, usize::from(comment.text_range().start()));
        if let Some(names) = body
            .strip_prefix("noinspection")
            .filter(|names| names.starts_with(char::is_whitespace))
        {
            self.noinspection(&line, listed(names));
            return;
        }
        let marker = MARKERS.into_iter().find_map(|(word, marker)| {
            let rest = body.strip_prefix(word)?;
            (rest.is_empty() || rest.starts_with(':') || rest.starts_with(char::is_whitespace))
                .then_some((marker, rest.trim_start()))
        });
        match marker {
            Some((Marker::Line(tool), rest)) => {
                let names = match rest.strip_prefix(':') {
                    Some(names) => names,
                    None if tool == SuppressionTool::Vlie => rest,
                    // Without a colon the rest is a remark.
                    None => "",
                };
                self.push(
                    line.start..line.end,
                    listed(names),
                    SuppressionSource::Marker(tool),
                );
            }
            Some((Marker::CheckstyleOff, _)) => {
                self.checkstyle_off.get_or_insert(line.start);
            }
            Some((Marker::CheckstyleOn, _)) => self.end_checkstyle(line.start),
            None => {}
        }
    }

    /// Every suppression found. An open Checkstyle range runs to the end of
    /// the file.
    pub(super) fn finish(mut self) -> Vec<Suppression> {
        self.end_checkstyle(self.text.len());
        self.found
    }

    /// `// noinspection A, B` covers the line after the comment's
    /// (REQ-1268).
    fn noinspection(&mut self, line: &Line, names: Box<[SmolStr]>) {
        if names.is_empty() {
            return;
        }
        if let Some(next) = line.next {
            let next = Line::around(self.text, next);
            self.push(next.start..next.end, names, SuppressionSource::Comment);
        }
    }

    fn end_checkstyle(&mut self, end: usize) {
        if let Some(start) = self.checkstyle_off.take() {
            self.push(
                start..end,
                Box::default(),
                SuppressionSource::Marker(SuppressionTool::Checkstyle),
            );
        }
    }

    fn push(
        &mut self,
        scope: std::ops::Range<usize>,
        names: Box<[SmolStr]>,
        source: SuppressionSource,
    ) {
        self.found.push(Suppression {
            scope: TextRange::new(
                TextSize::from(scope.start as u32),
                TextSize::from(scope.end as u32),
            ),
            names,
            source,
        });
    }
}

/// The names in a comment's list, which commas or spaces separate.
fn listed(names: &str) -> Box<[SmolStr]> {
    names
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|name| !name.is_empty())
        .map(SmolStr::new)
        .collect()
}

/// One line of a text. A line ends at `\n`, `\r` or `\r\n` (JLS 3.4), which
/// it doesn't include.
struct Line {
    start: usize,
    end: usize,
    /// Where the next line starts, unless this is the last.
    next: Option<usize>,
}

impl Line {
    /// The line that holds `offset`, a character boundary of `text`.
    fn around(text: &str, offset: usize) -> Self {
        let (before, after) = text.split_at(offset);
        let start = before.rfind(['\r', '\n']).map_or(0, |at| at + 1);
        let Some(length) = after.find(['\r', '\n']) else {
            return Self {
                start,
                end: text.len(),
                next: None,
            };
        };
        let end = offset + length;
        let terminator = if text[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        Self {
            start,
            end,
            next: Some(end + terminator),
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::super::suppressions;

    /// Java reads `\u000a` as a line end, so one line of the text can hold
    /// two comments, and a range that ends on the line it starts on covers
    /// nothing.
    #[test]
    fn a_checkstyle_range_can_start_and_end_on_one_line() {
        let source = "class Demo {\n// CHECKSTYLE:OFF \\u000a// CHECKSTYLE:ON\nint a;\n}";
        let (db, file) = TestDb::single_java(source);
        let entries = suppressions(db.db(), file);
        assert!(entries.iter().all(|s| s.scope.is_empty()), "{entries:?}");
    }

    /// Every comment form counts lines alike, by each of Java's terminators:
    /// a `noinspection` comment covers the line after its own, and a marker
    /// its own.
    #[test]
    fn a_comment_covers_its_line_after_any_terminator() {
        for end in ["\n", "\r\n", "\r"] {
            let source = format!(
                "class Demo {{{end}// noinspection unused{end}int a;{end}int b;{end}int c; // vlie:ignore{end}int d;{end}}}"
            );
            let (db, file) = TestDb::single_java(&source);
            let covered: Vec<&str> = suppressions(db.db(), file)
                .iter()
                .map(|s| &source[usize::from(s.scope.start())..usize::from(s.scope.end())])
                .collect();
            assert_eq!(covered, ["int a;", "int c; // vlie:ignore"], "{end:?}");
        }
    }
}
