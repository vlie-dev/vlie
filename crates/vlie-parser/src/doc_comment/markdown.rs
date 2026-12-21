// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Markdown structure javac's documentation comment parser reads in a
//! `///` comment (JEP 467): only enough of CommonMark's blocks to know where
//! literal code stands, so the tags in a code span or a code block are text.
//!
//! javac's `DocCommentParser.Markdown` keeps the open container blocks, list
//! items and block quotes, the kind of the current leaf block, and a serial
//! number that changes at every line that starts a new block, which ends a
//! code span left open. Each line is classified by its start alone, as its
//! `LineKind` patterns do; lists aren't modelled as a whole, so each item's
//! indentation is its own.

/// A container block that is open.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Container {
    /// A list item whose content starts at this indentation.
    ListItem(usize),
    /// A block quote whose content starts at this indentation.
    Quote(usize),
}

impl Container {
    fn indent(self) -> usize {
        match self {
            Container::ListItem(indent) | Container::Quote(indent) => indent,
        }
    }
}

/// The kind of the current leaf block.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Leaf {
    /// A heading, a thematic break, a blank line or nothing yet.
    #[default]
    None,
    Paragraph,
    FencedCode,
    IndentedCode,
}

/// The block state of a Markdown comment as its parser reads on.
#[derive(Clone, Debug, Default)]
pub(super) struct Blocks {
    pub(super) containers: Vec<Container>,
    pub(super) leaf: Leaf,
    /// Changes whenever a line starts a new block.
    pub(super) block_id: u32,
}

/// What a line is, read from its start (`DocCommentParser.LineKind`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum LineKind {
    Blank,
    AtxHeader,
    SetextUnderline,
    ThematicBreak,
    CodeFence,
    BulletedListItem,
    OrderedListItem,
    BlockQuote,
    Other,
}

/// What `line` is, tried in javac's order of the kinds, the first that
/// matches the whole line winning.
pub(super) fn line_kind(line: &[char]) -> LineKind {
    if line.iter().all(|c| c.is_whitespace()) {
        return LineKind::Blank;
    }
    if !matches!(
        line[0],
        '#' | '=' | '-' | '+' | '*' | '_' | '`' | '~' | '>' | '0'..='9'
    ) {
        return LineKind::Other;
    }
    let white = |c: &char| matches!(c, ' ' | '\t');
    if is_atx_header(line) {
        LineKind::AtxHeader
    } else if is_setext_underline(line, white) {
        LineKind::SetextUnderline
    } else if is_thematic_break(line, white) {
        LineKind::ThematicBreak
    } else if is_code_fence(line) {
        LineKind::CodeFence
    } else if matches!(line[0], '-' | '+' | '*') && line.get(1).is_some_and(white) {
        LineKind::BulletedListItem
    } else if is_ordered_list_item(line, white) {
        LineKind::OrderedListItem
    } else if line[0] == '>' {
        LineKind::BlockQuote
    } else {
        LineKind::Other
    }
}

/// `#{1,6}([ \t].*|$)`.
fn is_atx_header(line: &[char]) -> bool {
    let hashes = line.iter().take_while(|c| **c == '#').count();
    (1..=6).contains(&hashes) && line.get(hashes).is_none_or(|c| matches!(c, ' ' | '\t'))
}

/// `(=+|-+)[ \t]*`.
fn is_setext_underline(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let mark = line[0];
    if mark != '=' && mark != '-' {
        return false;
    }
    let run = line.iter().take_while(|c| **c == mark).count();
    line[run..].iter().all(white)
}

/// Three or more of one of `*`, `-` and `_`, each followed by spaces or tabs.
fn is_thematic_break(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let mark = line[0];
    if !matches!(mark, '*' | '-' | '_') {
        return false;
    }
    let marks = line.iter().filter(|c| **c == mark).count();
    marks >= 3 && line.iter().all(|c| *c == mark || white(c))
}

/// `` (`{3,}[^`]*+)|(~{3,}.*+) ``.
fn is_code_fence(line: &[char]) -> bool {
    let mark = line[0];
    if mark != '`' && mark != '~' {
        return false;
    }
    let run = line.iter().take_while(|c| **c == mark).count();
    run >= 3 && (mark == '~' || !line[run..].contains(&'`'))
}

/// `[0-9]{1,9}[.)][ \t].*`.
fn is_ordered_list_item(line: &[char], white: impl Fn(&char) -> bool) -> bool {
    let digits = line.iter().take_while(|c| c.is_ascii_digit()).count();
    (1..=9).contains(&digits)
        && line.get(digits).is_some_and(|c| matches!(c, '.' | ')'))
        && line.get(digits + 1).is_some_and(white)
}

impl Blocks {
    /// The indentation at which a line is an indented code block.
    pub(super) fn code_indent(&self) -> usize {
        self.containers.last().map_or(0, |c| c.indent()) + 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(line: &str) -> LineKind {
        line_kind(&line.chars().collect::<Vec<_>>())
    }

    #[test]
    fn a_line_is_classified_by_its_start() {
        assert_eq!(kind("   "), LineKind::Blank);
        assert_eq!(kind("## Title"), LineKind::AtxHeader);
        assert_eq!(kind("#######"), LineKind::Other);
        assert_eq!(kind("---"), LineKind::SetextUnderline);
        assert_eq!(kind("* * *"), LineKind::ThematicBreak);
        assert_eq!(kind("```java"), LineKind::CodeFence);
        assert_eq!(kind("```a`b"), LineKind::Other);
        assert_eq!(kind("~~~ x"), LineKind::CodeFence);
        assert_eq!(kind("- item"), LineKind::BulletedListItem);
        assert_eq!(kind("12. item"), LineKind::OrderedListItem);
        assert_eq!(kind("> quote"), LineKind::BlockQuote);
        assert_eq!(kind("text"), LineKind::Other);
    }
}
