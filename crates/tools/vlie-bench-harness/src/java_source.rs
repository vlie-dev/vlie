// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bytes of Java source that are code, for the scenarios that cut or
//! paste it: braces and semicolons in comments and literals count for none.

/// One byte of code, outside comments and literals, with the brace depth
/// before it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Code {
    /// Byte offset in the source.
    pub at: usize,
    /// The code byte.
    pub byte: u8,
    /// Brace nesting before this byte.
    pub depth: u32,
}

/// Every byte of Java `text` outside comments, string and character
/// literals and text blocks.
pub fn code(text: &str) -> Vec<Code> {
    scan(text).0
}

/// Code bytes and whether a newline can safely terminate the last line.
pub fn scan(text: &str) -> (Vec<Code>, bool) {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0u32;
    let mut i = 0;
    let mut closed = true;
    while i < bytes.len() {
        if let Some((end, complete)) = skipped_span(text, i) {
            i = end;
            closed = complete;
        } else {
            out.push(Code {
                at: i,
                byte: bytes[i],
                depth,
            });
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
            closed = true;
        }
    }
    (out, closed)
}

/// End of a comment or literal starting at i.
pub fn skipped(text: &str, i: usize) -> Option<usize> {
    skipped_span(text, i).map(|(end, _)| end)
}

fn skipped_span(text: &str, i: usize) -> Option<(usize, bool)> {
    let bytes = text.as_bytes();
    let rest = bytes.get(i..)?;
    let quoted = |mut at: usize, close: &[u8], one_line: bool| {
        while at < bytes.len() {
            if one_line && matches!(bytes[at], b'\r' | b'\n') {
                return (at, false);
            }
            if bytes[at..].starts_with(close) {
                return (at + close.len(), true);
            }
            if bytes[at] == b'\\' {
                at += 1;
                if at == bytes.len() || one_line && matches!(bytes[at], b'\r' | b'\n') {
                    return (at, false);
                }
            }
            // Every iteration starts on a character boundary, including the
            // character escaped by a backslash.
            at += text[at..].chars().next().map_or(0, char::len_utf8);
        }
        (bytes.len(), false)
    };
    match rest {
        [b'"', b'"', b'"', ..] => Some(quoted(i + 3, b"\"\"\"", false)),
        [quote @ (b'"' | b'\''), ..] => Some(quoted(i + 1, &[*quote], true)),
        [b'/', b'/', ..] => Some((
            rest.iter()
                .position(|b| *b == b'\n')
                .map_or(bytes.len(), |n| i + n),
            true,
        )),
        [b'/', b'*', ..] => Some(
            rest[2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or((bytes.len(), false), |n| (i + n + 4, true)),
        ),
        _ => None,
    }
}

/// Whether `line` holds one import declaration and nothing else.
pub fn is_lone_import(line: &str) -> bool {
    line.trim_start().starts_with("import ")
        && line.trim_end().ends_with(';')
        && line.matches(';').count() == 1
}

/// The byte offset of the `;` that ends the statement holding byte `from`:
/// the first one outside strings and comments at the statement's level,
/// once every parenthesis or bracket open at `from` has closed, so a select
/// among a call's arguments ends with the call's statement. `None` when a
/// `}` closes the statement's block first, or when a `{` opens at its level
/// after a parenthesis open at `from` closed, as after a `for` header.
pub fn statement_end(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut open: Vec<u8> = Vec::new();
    // The nesting of the statement's level, and whether `from` is inside
    // parentheses or brackets on it.
    let mut level: Option<(usize, bool)> = None;
    let mut i = 0;
    while i < bytes.len() {
        if level.is_none() && i >= from {
            let inner = open.iter().rev().take_while(|b| **b != b'{').count();
            level = Some((open.len() - inner, inner > 0));
        }
        if let Some(end) = skipped(text, i) {
            i = end;
            continue;
        }
        match bytes[i] {
            bracket @ (b'(' | b'[' | b'{') => {
                if bracket == b'{'
                    && let Some((depth, true)) = level
                    && open.len() == depth
                {
                    return None;
                }
                open.push(bracket);
            }
            b')' | b']' | b'}' => {
                open.pop();
                if level.is_some_and(|(depth, _)| open.len() < depth) {
                    return None;
                }
            }
            b';' if level.is_some_and(|(depth, _)| open.len() == depth) => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}
