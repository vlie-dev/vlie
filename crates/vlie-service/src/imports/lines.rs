// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The lines an import stands on, and the text that shares them.

use rowan::{TextRange, TextSize};

use super::Import;
use crate::formatting::{line_ending, with_line_ending};

/// `statement`, which replaces `import`, with every comment of `import`: those
/// before and after it on its line at their places, and those inside it after
/// the statement.
pub(super) fn with_comments(text: &str, import: &Import, statement: &str) -> String {
    let part = |from: TextSize, to: TextSize| {
        text.get(usize::from(from)..usize::from(to))
            .unwrap_or_default()
    };
    let mut out = part(import.commented.start(), import.statement.start()).to_owned();
    out.push_str(statement);
    for &comment in &import.inner_comments {
        out.push(' ');
        out.push_str(part(comment.start(), comment.end()));
    }
    out.push_str(part(import.statement.end(), import.commented.end()));
    out
}

/// The line break that `statement`, written last at `end`, needs after it:
/// code after it on the line would continue a Kotlin import without a
/// semicolon, and a line comment would take that code in.
pub(super) fn line_break_after(text: &str, end: TextSize, statement: &str) -> &'static str {
    let rest = text.get(usize::from(end)..).unwrap_or_default();
    let line = rest.split('\n').next().unwrap_or_default().trim();
    let code = !line.is_empty() && !line.starts_with("/*") && !line.starts_with("//");
    if code && !statement.ends_with(';') || statement.contains("//") && !line.is_empty() {
        "\n"
    } else {
        ""
    }
}

/// Whether the text from `start` to `end`, between two imports, only
/// separates them.
pub(super) fn only_separates(text: &str, start: TextSize, end: TextSize) -> bool {
    text.get(usize::from(start)..usize::from(end))
        .is_some_and(|gap| gap.chars().all(|c| c.is_whitespace() || c == ';'))
}

/// `statement` grown to its whole line with the line break when nothing
/// else is on the line, so deleting it leaves no blank line (REQ-8771).
pub(super) fn line_of(text: &str, statement: TextRange) -> TextRange {
    let (start, end) = (usize::from(statement.start()), usize::from(statement.end()));
    let (Some(before), Some(after)) = (text.get(..start), text.get(end..)) else {
        return statement;
    };
    let line_start = before.rfind('\n').map_or(0, |n| n + 1);
    let line_end = after.find('\n').map_or(text.len(), |n| end + n + 1);
    let alone = before[line_start..].trim().is_empty() && text[end..line_end].trim().is_empty();
    let size = |n: usize| TextSize::try_from(n).ok();
    match (alone, size(line_start), size(line_end)) {
        (true, Some(from), Some(to)) => TextRange::new(from, to),
        _ => statement,
    }
}

/// The whitespace before `import` and its comments on their line; empty when
/// code is there.
pub(super) fn indent_of<'a>(text: &'a str, import: &Import) -> &'a str {
    let before = text
        .get(..usize::from(import.commented.start()))
        .unwrap_or_default();
    let indent = &before[before.rfind('\n').map_or(0, |n| n + 1)..];
    if indent.trim().is_empty() { indent } else { "" }
}

/// `ops`, which don't overlap, as one edit over the span they cover, with the
/// line endings of `text`.
pub(super) fn splice(text: &str, mut ops: Vec<(TextRange, String)>) -> Option<(TextRange, String)> {
    ops.sort_by_key(|(range, _)| (range.start(), range.end()));
    let start = ops.first()?.0.start();
    let ending = line_ending(text);
    let mut end = start;
    let mut out = String::new();
    for (range, insert) in ops {
        if range.start() < end {
            return None;
        }
        out.push_str(text.get(usize::from(end)..usize::from(range.start()))?);
        out.push_str(&with_line_ending(insert, ending));
        end = range.end();
    }
    Some((TextRange::new(start, end), out))
}
