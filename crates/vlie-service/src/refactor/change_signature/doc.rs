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
pub(in crate::refactor) fn parameter_tag(comment: &str, name: &str) -> Option<Range<usize>> {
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
    let index = lines.iter().position(|line| documents(line.text, name))?;
    let tag = &lines[index];
    // The first line holds the comment's opening, and the last its end.
    let next = lines[index + 1..]
        .iter()
        .find(|line| line.text.starts_with('@') || line.text.starts_with("*/"));
    let end = comment.rfind("*/").unwrap_or(comment.len());
    Some(match (index, next) {
        (0, Some(next)) => tag.text_start..next.text_start,
        (_, Some(next)) => tag.start..next.start,
        (_, None) => tag.text_start..end,
    })
}

/// Whether the text of a line starts the tag of the parameter `name`:
/// `@param name` or KDoc's `@param[name]`.
fn documents(text: &str, name: &str) -> bool {
    let Some(rest) = text.strip_prefix("@param") else {
        return false;
    };
    let rest = match rest.strip_prefix('[') {
        Some(bracketed) => bracketed,
        None if rest.starts_with(char::is_whitespace) => rest.trim_start(),
        None => return false,
    };
    rest.strip_prefix(name)
        .is_some_and(|after| after.is_empty() || after.starts_with([' ', '\t', '\r', '\n', ']']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_ends_at_the_next_tag_or_the_comment_end() {
        for (comment, name, left) in [
            (
                "/**\n * Runs.\n * @param a first\n *   more\n * @param b second\n */",
                "a",
                "/**\n * Runs.\n * @param b second\n */",
            ),
            (
                "/**\n * Runs.\n * @param a first\n * @param b second\n */",
                "b",
                "/**\n * Runs.\n * @param a first\n */",
            ),
            ("/** @param a first */", "a", "/** */"),
            (
                "/** @param a first\n * @param b second */",
                "a",
                "/** @param b second */",
            ),
            ("/** @param[a] first */", "a", "/** */"),
        ] {
            let mut text = comment.to_owned();
            text.replace_range(parameter_tag(comment, name).unwrap(), "");
            assert_eq!(text, left, "{comment}");
        }
    }

    #[test]
    fn a_tag_of_another_parameter_is_left() {
        for comment in ["/** @param ab x */", "/** a */", "/** @parameter a */", ""] {
            assert_eq!(parameter_tag(comment, "a"), None, "{comment}");
        }
    }
}
