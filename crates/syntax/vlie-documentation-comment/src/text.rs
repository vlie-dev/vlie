// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text javac's documentation comment parser reads from a `/** */`
//! comment, with the place each character has in the comment token.
//!
//! javac drops the `/**` and the `*/`, and from each line the white space
//! and the `*`s that lead it. A line with no leading `*` keeps its white
//! space. The lines are joined with `\n`, and `\uXXXX` escapes are
//! translated first, as they are everywhere in the source (JLS 3.3).

use vlie_syntax::lexer::java_cursor::translate_unicode_escapes;

/// The characters of a comment's text, each with the byte offset in the
/// comment token it comes from.
pub(super) struct CommentText {
    pub(super) chars: Vec<char>,
    /// One offset for each character, then the offset the text ends at.
    pub(super) offsets: Vec<u32>,
}

fn is_line_white(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{000C}')
}

/// The text of a closed `/** */` comment token, or `None` for any other
/// token text.
pub(super) fn block_comment_text(token: &str) -> Option<CommentText> {
    let (chars, offsets) = translate_unicode_escapes(token);
    let n = chars.len();
    if n < 5 || chars[..3] != ['/', '*', '*'] || chars[n - 2..] != ['*', '/'] {
        return None;
    }
    // The text runs up to the final `*/`.
    let end = n - 2;
    let mut text = CommentText {
        chars: Vec::new(),
        offsets: Vec::new(),
    };
    let mut i = 3;
    let stars = chars[i..end].iter().take_while(|c| **c == '*').count();
    if stars > 0 && i + stars == end {
        text.offsets.push(offsets[end]);
        return Some(text);
    }
    i += stars;
    while i < end && is_line_white(chars[i]) {
        i += 1;
    }
    if i < end && chars[i] == '\r' {
        i += 1;
    }
    if i < end && chars[i] == '\n' {
        i += 1;
    }
    let mut first = true;
    let mut previous_end = 0;
    while i <= end {
        let start = i;
        while i < end && chars[i] != '\n' && chars[i] != '\r' {
            i += 1;
        }
        // The last line ends at the `*/`, which belongs to no line.
        let line_end = if i == end { end } else { i };
        let (from, to) = trim_line(&chars, start, line_end, i == end);
        if !first {
            // javac places the line break at the end of the line before.
            text.chars.push('\n');
            text.offsets.push(offsets[previous_end]);
        }
        first = false;
        previous_end = to;
        for k in from..to {
            text.chars.push(chars[k]);
            text.offsets.push(offsets[k]);
        }
        if i == end {
            break;
        }
        if chars[i] == '\r' {
            i += 1;
        }
        if i < end && chars[i] == '\n' {
            i += 1;
        }
    }
    text.offsets.push(offsets[last_text_end(&chars, end)]);
    Some(text)
}

/// The text of a Markdown comment (JEP 467), a run of `///` lines, each
/// given as its token's text and the token's offset from the first line's
/// start, or `None` when a line isn't a `///` comment.
///
/// javac's `JavaTokenizer.scanDocComment` drops each line's `///`, then the
/// indentation every line with content shares (`getJavadocLineCommentIndent`:
/// the fewest spaces, tabs or form feeds after a `///` that some content
/// follows), and joins the lines with `\n`.
pub(super) fn markdown_comment_text(lines: &[(&str, u32)]) -> Option<CommentText> {
    let lines: Vec<(Vec<char>, Vec<u32>)> = lines
        .iter()
        .map(|(token, at)| {
            let (chars, offsets) = translate_unicode_escapes(token);
            let offsets = offsets.into_iter().map(|o| o + at).collect();
            (chars, offsets)
        })
        .collect();
    if lines
        .iter()
        .any(|(chars, _)| chars.get(..3) != Some(&['/', '/', '/'][..]))
    {
        return None;
    }
    let indent = lines
        .iter()
        .filter_map(|(chars, _)| {
            let white = chars[3..].iter().take_while(|c| is_line_white(**c)).count();
            (3 + white < chars.len()).then_some(white)
        })
        .min()
        .unwrap_or(0);
    let mut text = CommentText {
        chars: Vec::new(),
        offsets: Vec::new(),
    };
    let mut previous_end = None;
    for (chars, offsets) in &lines {
        let from = (3 + indent).min(chars.len());
        if let Some(end) = previous_end {
            // As for a `/** */` comment, the line break stands at the end of
            // the line before.
            text.chars.push('\n');
            text.offsets.push(end);
        }
        text.chars.extend_from_slice(&chars[from..]);
        text.offsets.extend_from_slice(&offsets[from..chars.len()]);
        previous_end = Some(offsets[chars.len()]);
    }
    text.offsets.push(previous_end.unwrap_or(0));
    Some(text)
}

/// Where the text of a comment ends: at the run of `*`s that starts its
/// closing `*/`.
fn last_text_end(chars: &[char], end: usize) -> usize {
    let mut at = end;
    while at > 3 && chars[at - 1] == '*' {
        at -= 1;
    }
    at
}

/// The part of the line `start..end` the text keeps. The last line loses
/// the `*`s before the closing `/`, and the line before them too when it is
/// only white space. Every line then loses its leading white space and
/// `*`s, or keeps its white space when no `*` follows it.
fn trim_line(chars: &[char], start: usize, end: usize, last: bool) -> (usize, usize) {
    let mut to = end;
    if last {
        // A run of `*`s that no `/` follows counts as white space, with the
        // character after it judged alone, as javac scans the line.
        let mut all_white = true;
        let mut p = start;
        while p < chars.len() {
            if chars[p] == '*' {
                let mut q = p;
                while q < chars.len() && chars[q] == '*' {
                    q += 1;
                }
                if chars.get(q) == Some(&'/') {
                    to = p;
                    break;
                }
                all_white &= chars.get(q).is_some_and(|c| is_line_white(*c));
                p = q + 1;
            } else {
                all_white &= is_line_white(chars[p]);
                p += 1;
            }
        }
        if all_white {
            return (to, to);
        }
    }
    let mut from = start;
    while from < to && is_line_white(chars[from]) {
        from += 1;
    }
    if from == to {
        return (to, to);
    }
    if chars[from] == '*' {
        while from < to && chars[from] == '*' {
            from += 1;
        }
        (from, to)
    } else {
        (start, to)
    }
}
