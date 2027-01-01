// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic formatting shared across all gold output stages.
//!
//! A gold shows each range as `line:column..line:column`, both one-based and
//! counted in the whole fixture, so a reader finds the position in the file
//! they have open rather than counting bytes (REQ-9406). The end is exclusive.

use std::fmt;

use vlie_core::FileId;
use vlie_diagnostics::Diagnostic;

/// A one-based line and column in a fixture, the column counted in characters.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineCol {
    /// The one-based line in the whole fixture.
    pub line: usize,
    /// The one-based column, counted in Unicode scalar values from the line start.
    pub column: usize,
}

impl fmt::Display for LineCol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// One embedded file's text and the fixture line it starts on, the two facts
/// that turn a byte offset in the file into a fixture [`LineCol`].
#[derive(Copy, Clone, Debug)]
pub struct FileText<'a> {
    /// The file's content, which the diagnostic's byte offsets index.
    pub content: &'a str,
    /// The zero-based fixture line on which `content` starts.
    pub first_line: usize,
}

impl FileText<'_> {
    /// The fixture position of byte `offset` in this file. An offset past the
    /// end or inside a character resolves to the nearest earlier boundary.
    pub fn line_col(&self, offset: usize) -> LineCol {
        let mut offset = offset.min(self.content.len());
        while !self.content.is_char_boundary(offset) {
            offset -= 1;
        }
        let before = &self.content[..offset];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        LineCol {
            line: self.first_line + before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
        }
    }
}

/// Format a single diagnostic row: code, name, message, its range as
/// `line:column..line:column` and the text it covers, followed by one
/// `related` line per related location.
///
/// `file` is the text the diagnostic's range indexes, and `related_file` finds
/// the text of the file a related location names, which in a multi-file
/// fixture may be another embedded file. A related location in no embedded
/// file shows its byte range.
pub fn format_row<'a>(
    file: FileText<'a>,
    diag: &Diagnostic,
    related_file: &dyn Fn(FileId) -> Option<FileText<'a>>,
) -> String {
    let start = u32::from(diag.range.start()) as usize;
    let end = u32::from(diag.range.end()) as usize;
    let text = file
        .content
        .get(start..end.min(file.content.len()))
        .unwrap_or("")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    let range_str = format!("{}..{}", file.line_col(start), file.line_col(end));
    let mut row = format!(
        "{:<8}  {:<35}  {:<50}  {:<12}  \"{}\"\n",
        diag.code(),
        diag.kind.name(),
        &*diag.message(),
        range_str,
        text
    );
    // The position javac reports the diagnostic at, where it records one
    // apart from its range's start (ADR-0531).
    let reported = u32::from(diag.reported_at()) as usize;
    if reported != start {
        row.push_str(&format!(
            "          reported  {}\n",
            file.line_col(reported)
        ));
    }
    for related in diag.related() {
        let start = u32::from(related.range.start()) as usize;
        let end = u32::from(related.range.end()) as usize;
        let range = match related_file(related.file) {
            Some(text) => format!("{}..{}", text.line_col(start), text.line_col(end)),
            None => format!("bytes {start}..{end}"),
        };
        row.push_str(&format!(
            "          related  {range}  \"{}\"\n",
            related.message
        ));
    }
    row
}
