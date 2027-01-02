// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The tag of a parameter in the documentation comment of its function.

use std::ops::Range;

/// A line of a comment: where it starts, and where its text does, past the
/// indentation and the comment's own marks.
struct Line<'a> {
    start: usize,
    text_start: usize,
    text: &'a str,
}

/// The bytes of `comment`, a Javadoc or KDoc comment, that the `@param` tag of
/// `name` takes: from the tag to the next one or the end of the comment.
pub fn parameter_tag(comment: &str, name: &str) -> Option<Range<usize>> {
    let mut start = 0;
    let lines: Vec<Line<'_>> = comment
        .split_inclusive('\n')
        .map(|line| {
            let marked = if start == 0 {
                line.trim_start().trim_start_matches("/**")
            } else {
                let unindented = line.trim_start();
                match unindented.strip_prefix('*') {
                    Some(text) if !text.starts_with('/') => text,
                    _ => unindented,
                }
            };
            let text = marked.trim_start_matches([' ', '\t']);
            let line_start = start;
            start += line.len();
            Line {
                start: line_start,
                text_start: line_start + line.len() - text.len(),
                text,
            }
        })
        .collect();
    let (index, tag_start, tag_text) = lines.iter().enumerate().find_map(|(i, line)| {
        if documents(line.text, name) {
            return Some((i, line.text_start, line.text));
        }
        if line.text.starts_with('@') {
            for (offset, _) in line.text.char_indices() {
                if is_block_tag(line.text, offset) && documents(&line.text[offset..], name) {
                    return Some((i, line.text_start + offset, &line.text[offset..]));
                }
            }
        }
        None
    })?;
    let tag = &lines[index];
    let at_line_start = tag_start == tag.text_start;
    // The first line holds the comment's opening, and the last its end.
    let next = lines[index + 1..]
        .iter()
        .find(|line| line.text.starts_with('@') || line.text.starts_with("*/"));
    let end = comment.rfind("*/").unwrap_or(comment.len());
    // Stop before another block `@tag` written on the same single line,
    // without breaking email addresses (`a@example.com`) or inline tags
    // (`{@link Foo}`).
    let same_line_end = tag_text
        .char_indices()
        .skip(1)
        .find_map(|(offset, _)| is_block_tag(tag_text, offset).then_some(tag_start + offset));
    Some(match (index, at_line_start, same_line_end, next) {
        (_, _, Some(same_end), _) => tag_start..same_end,
        (0, _, None, Some(next)) => tag_start..next.text_start,
        (_, false, None, Some(next)) => tag_start..next.text_start,
        (_, true, None, Some(next)) => tag.start..next.start,
        (_, _, None, None) => tag_start..end,
    })
}

/// Whether `text[offset..]` begins a Javadoc/KDoc block tag on the same line:
/// an `@` preceded by whitespace (excluding emails like `a@example.com` and
/// inline tags like `{@link Foo}`) and followed by an ASCII tag name.
fn is_block_tag(text: &str, offset: usize) -> bool {
    let bytes = text.as_bytes();
    bytes.get(offset) == Some(&b'@')
        && offset > 0
        && matches!(bytes[offset - 1], b' ' | b'\t')
        && bytes.get(offset + 1).is_some_and(u8::is_ascii_alphabetic)
}

/// Whether the text of a line starts the tag of the parameter `name`:
/// `@param name` or KDoc's `@param[name]`.
fn documents(text: &str, name: &str) -> bool {
    let Some(rest) = text.strip_prefix("@param") else {
        return false;
    };
    if let Some(bracketed) = rest.strip_prefix('[') {
        return bracketed
            .strip_prefix(name)
            .is_some_and(|after| after.starts_with(']'));
    }
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let rest = rest.trim_start();
    rest.strip_prefix(name).is_some_and(|after| {
        after.is_empty() || after.starts_with([' ', '\t', '\r', '\n']) || after.starts_with("*/")
    })
}
