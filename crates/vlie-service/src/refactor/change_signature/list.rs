// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Comma-separated lists: the items between the parentheses of a parameter
//! or argument list, and the comments that belong to each.

use std::ops::Range;

use rowan::{TextRange, TextSize};
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

/// The items of one list.
pub(in crate::refactor) struct List {
    /// The offset past the opening parenthesis.
    pub(in crate::refactor) open: TextSize,
    /// Whether a comment follows the opening parenthesis on its line.
    open_note: bool,
    items: Vec<Item>,
    /// Where an emptied list closes: the closing parenthesis, or the offset
    /// past the last item where a comment stands between them.
    pub(in crate::refactor) close: TextSize,
}

/// One item, with its separator.
struct Item {
    /// The item's text, with the comments before it and between it and its
    /// comma.
    range: TextRange,
    comma: Option<TextRange>,
    /// The comment that ends the item's line after its comma, or after the
    /// item where it has none, with the whitespace before it.
    note: Option<TextRange>,
    /// Whether the line ends after the item, its comma and its note, so a
    /// line comment can stand there.
    ends_line: bool,
}

impl Item {
    /// The offset past the item and its comma.
    fn separated(&self) -> TextSize {
        self.comma.map_or(self.range.end(), TextRange::end)
    }

    /// The offset past everything that belongs to the item.
    fn end(&self) -> TextSize {
        self.note.map_or(self.separated(), TextRange::end)
    }

    /// Where the item's note stands, empty where it has none.
    fn note_range(&self) -> TextRange {
        self.note.unwrap_or(TextRange::empty(self.separated()))
    }
}

/// A token of the list as the layout reads it.
struct Piece {
    range: TextRange,
    kind: PieceKind,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum PieceKind {
    Space,
    Newline,
    LineComment,
    BlockComment,
    Code,
}

impl List {
    /// The list `node`, a parameter or an argument list, or `None` when a
    /// parenthesis is missing.
    pub(in crate::refactor) fn of(node: &SyntaxNode) -> Option<Self> {
        let own: Vec<_> = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .collect();
        let open = own.iter().find(|t| t.kind() == SyntaxKind::L_PAREN)?;
        let close = own.iter().rfind(|t| t.kind() == SyntaxKind::R_PAREN)?;
        let commas: Vec<TextRange> = own
            .iter()
            .filter(|t| t.kind() == SyntaxKind::COMMA)
            .map(|t| t.text_range())
            .collect();
        let (open, close) = (open.text_range().end(), close.text_range().start());
        let pieces: Vec<Piece> = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .map(|token| Piece {
                range: token.text_range(),
                kind: match token.kind() {
                    SyntaxKind::LINE_COMMENT => PieceKind::LineComment,
                    kind if kind.is_trivia() && !token.text().trim().is_empty() => {
                        PieceKind::BlockComment
                    }
                    _ if token.text().trim().is_empty() => {
                        if token.text().contains(['\n', '\r']) {
                            PieceKind::Newline
                        } else {
                            PieceKind::Space
                        }
                    }
                    _ => PieceKind::Code,
                },
            })
            .collect();
        let mut list = List {
            open,
            open_note: false,
            items: Vec::new(),
            close,
        };
        let starts = std::iter::once(open).chain(commas.iter().map(|comma| comma.end()));
        let ends = commas
            .iter()
            .map(|&comma| (comma.start(), Some(comma)))
            .chain(std::iter::once((close, None)));
        for (start, (end, comma)) in starts.zip(ends) {
            let region: Vec<&Piece> = pieces
                .iter()
                .filter(|p| p.range.start() >= start && p.range.end() <= end)
                .collect();
            list.region(start, &region, comma);
        }
        let end = list.items.last().map_or(open, Item::end);
        if pieces
            .iter()
            .filter(|p| p.range.start() >= end && p.range.end() <= close)
            .any(|p| matches!(p.kind, PieceKind::LineComment | PieceKind::BlockComment))
        {
            list.close = end;
        }
        Some(list)
    }

    /// Read the tokens between two separators: the previous item's note, then
    /// one item, unless the list ends in a comma or is empty.
    fn region(&mut self, start: TextSize, region: &[&Piece], comma: Option<TextRange>) {
        let (note, ends_line) = line_rest(region);
        let note = note.map(|end| TextRange::new(start, end));
        match self.items.last_mut() {
            Some(previous) => {
                previous.note = note;
                previous.ends_line = ends_line;
            }
            None => self.open_note = note.is_some(),
        }
        let after = note.map_or(start, TextRange::end);
        let written = |p: &&&Piece| {
            p.range.start() >= after && !matches!(p.kind, PieceKind::Space | PieceKind::Newline)
        };
        let Some(code) = region.iter().rposition(|p| p.kind == PieceKind::Code) else {
            return;
        };
        let Some(first) = region.iter().find(written) else {
            return;
        };
        // A comment on the item's own line belongs to it, but a line comment
        // would hide what follows it anywhere else, so it is a note.
        let last = region[code..]
            .iter()
            .take_while(|p| !matches!(p.kind, PieceKind::LineComment | PieceKind::Newline))
            .filter(|p| p.kind != PieceKind::Space)
            .last()
            .map_or(region[code].range, |p| p.range);
        let mut item = Item {
            range: TextRange::new(first.range.start(), last.end()),
            comma,
            note: None,
            ends_line: false,
        };
        if comma.is_none() {
            let rest: Vec<&Piece> = region
                .iter()
                .copied()
                .filter(|p| p.range.start() >= last.end())
                .collect();
            let (note, ends_line) = line_rest(&rest);
            item.note = note.map(|end| TextRange::new(last.end(), end));
            item.ends_line = ends_line;
        }
        self.items.push(item);
    }

    /// The number of items.
    pub(in crate::refactor) fn len(&self) -> usize {
        self.items.len()
    }

    /// The text of the item at `index`, with its comments.
    pub(in crate::refactor) fn item(&self, index: usize) -> TextRange {
        self.items[index].range
    }

    /// The ranges to delete so that the items `run` are gone with their
    /// separators and comments.
    pub(in crate::refactor) fn removal(&self, run: &Range<usize>) -> Vec<TextRange> {
        let (first, last) = (&self.items[run.start], &self.items[run.end - 1]);
        if let Some(next) = self.items.get(run.end) {
            return vec![TextRange::new(first.range.start(), next.range.start())];
        }
        let Some(previous) = run.start.checked_sub(1).map(|index| &self.items[index]) else {
            return vec![if self.open_note {
                TextRange::new(first.range.start(), last.end())
            } else {
                TextRange::new(self.open, self.close)
            }];
        };
        let rest = TextRange::new(previous.end(), last.end());
        match previous.comma {
            // A trailing comma stays one.
            Some(_) if last.comma.is_some() => vec![rest],
            Some(comma) if previous.note.is_some() => vec![comma, rest],
            Some(comma) => vec![TextRange::new(comma.start(), rest.end())],
            None => vec![rest],
        }
    }

    /// The ranges that trade their text when the items at `left` and
    /// `left + 1` trade places: the items, and the comments that end their
    /// lines where both can hold one.
    pub(in crate::refactor) fn swaps(&self, left: usize) -> Vec<(TextRange, TextRange)> {
        let (left, right) = (&self.items[left], &self.items[left + 1]);
        let mut swaps = vec![(left.range, right.range)];
        if (left.note.is_some() || right.note.is_some()) && left.ends_line && right.ends_line {
            swaps.push((left.note_range(), right.note_range()));
        }
        swaps
    }

    /// Insert one item before the given index, or append at the end.
    pub(super) fn insert_at(&self, edits: &mut super::edits::Edits, index: usize, text: &str) {
        if index < self.len() {
            edits.insert(self.item(index).start(), &format!("{text}, "));
        } else {
            self.append(edits, text);
        }
    }

    /// Append one item, keeping an existing trailing comma.
    pub(super) fn append(&self, edits: &mut super::edits::Edits, text: &str) {
        let prefix = if self.items.is_empty() { "" } else { ", " };
        edits.insert(self.end(), &format!("{prefix}{text}"));
    }

    /// The offset past the last item, for one written after it, or past the
    /// opening parenthesis of an empty list.
    pub(in crate::refactor) fn end(&self) -> TextSize {
        self.items.last().map_or(self.open, |item| item.range.end())
    }
}

/// The end of the comments that `pieces` start with and that end their line,
/// and whether the line ends there at all.
fn line_rest(pieces: &[&Piece]) -> (Option<TextSize>, bool) {
    let mut end = None;
    for piece in pieces {
        match piece.kind {
            PieceKind::Space => {}
            PieceKind::LineComment => return (Some(piece.range.end()), true),
            PieceKind::BlockComment => end = Some(piece.range.end()),
            PieceKind::Newline => return (end, true),
            PieceKind::Code => return (None, false),
        }
    }
    (None, false)
}
