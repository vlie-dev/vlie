// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! UTF-16 document coordinates and edits shared by benchmark workloads.

use crate::facts::schema::Pos;

/// The character just before `at` in `text`.
pub fn char_before(text: &str, at: Pos) -> Option<char> {
    let end = offset(text, at)?;
    text[..end].chars().next_back()
}

/// Line `line` of `text`, without its line break.
pub fn line_text(text: &str, line: u32) -> Option<&str> {
    let start = offset(text, Pos(line, 0))?;
    let rest = &text[start..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    Some(line.strip_suffix('\r').unwrap_or(line))
}

/// The whitespace before `at` on its line, or nothing when other text
/// precedes it.
fn indent_before(text: &str, at: Pos) -> &str {
    let (Some(start), Some(end)) = (offset(text, Pos(at.line(), 0)), offset(text, at)) else {
        return "";
    };
    let before = &text[start..end];
    if before.chars().all(char::is_whitespace) {
        before
    } else {
        ""
    }
}

/// What to insert at the statement start `at` so that `line` stands on a line
/// of its own, indented as the statement, and where the inserted text ends.
pub fn line_insertion(text: &str, at: Pos, line: &str) -> Option<(String, Pos)> {
    offset(text, at)?;
    let next_line = at.line().checked_add(1)?;
    let indent = indent_before(text, at);
    Some((
        format!("{line}\n{indent}"),
        Pos(next_line, utf16_len(indent)),
    ))
}

/// Whether `name` is written at `at` in `text`.
pub fn is_written(text: &str, at: Pos, name: &str) -> bool {
    offset(text, at)
        .zip(
            at.character()
                .checked_add(utf16_len(name))
                .and_then(|column| offset(text, Pos(at.line(), column))),
        )
        .is_some_and(|(from, to)| text[from..to] == *name)
}

/// The first `n` characters of `name`.
pub fn prefix(name: &str, n: usize) -> String {
    name.chars().take(n).collect()
}

/// The length of `text` in UTF-16 code units.
pub fn utf16_len(text: &str) -> u32 {
    text.chars().map(|c| c.len_utf16() as u32).sum()
}

/// The `k`th keystroke of typing `name` at `at`, counting from 1: where it
/// inserts, after the `k - 1` characters already typed, and what.
pub fn keystroke(at: Pos, name: &str, k: usize) -> (Pos, String) {
    let typed = prefix(name, k - 1);
    let key: String = name.chars().skip(k - 1).take(1).collect();
    (at.shifted(utf16_len(&typed)), key)
}

/// The byte offset of the UTF-16 position `at` in `text`, or `None` when it
/// is past the line's end or splits a character.
pub fn offset(text: &str, at: Pos) -> Option<usize> {
    let mut start = 0;
    for _ in 0..at.line() {
        start += text[start..].find('\n')? + 1;
    }
    let rest = &text[start..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut units = 0;
    for (i, c) in line.char_indices() {
        if units == at.character() {
            return Some(start + i);
        }
        units += c.len_utf16() as u32;
    }
    (units == at.character()).then_some(start + line.len())
}

/// The UTF-16 position of the byte offset `at` in `text`.
pub fn pos_of(text: &str, at: usize) -> Pos {
    let before = &text[..at];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = before.matches('\n').count() as u32;
    Pos(line, utf16_len(&before[line_start..]))
}

/// Replace `start..end` of `text` with `new`, or `None` when the range is
/// outside the text or reversed.
pub fn replace(text: &str, start: Pos, end: Pos, new: &str) -> Option<String> {
    let (from, to) = (offset(text, start)?, offset(text, end)?);
    if from > to {
        return None;
    }
    Some(format!("{}{new}{}", &text[..from], &text[to..]))
}
