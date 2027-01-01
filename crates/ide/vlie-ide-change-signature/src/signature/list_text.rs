// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text of a parameter or argument list whose items change places, are
//! removed or are added, with the comments and line breaks of the old one.

use rowan::TextRange;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind::{L_PAREN, R_PAREN};

use crate::refactor::change_signature::{Refusal, edits::Edits, list::List};

/// An item of the new list: its text, and its place in the old list where it
/// has one.
pub struct Item {
    pub old: Option<usize>,
    pub text: String,
}

/// What stands between an item and the next, or the closing parenthesis.
struct Gap<'a> {
    /// Whether it has a comma.
    comma: bool,
    /// The comments there, with the space before them.
    note: String,
    /// The space after the comma and the comments.
    space: &'a str,
}

/// Reads `text`, which holds at most one comma, comments and space.
fn gap(text: &str) -> Gap<'_> {
    let mut comma = None;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let at = text.len() - rest.len();
        let length = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else {
            if first == ',' {
                comma = Some(at);
            }
            first.len_utf8()
        };
        rest = &rest[length..];
    }
    let (before, after) = comma.map_or(("", text), |at| (&text[..at], &text[at + 1..]));
    let note = format!("{before}{after}").trim_end().to_owned();
    Gap {
        comma: comma.is_some(),
        note,
        space: &after[after.trim_end().len()..],
    }
}

/// Puts `items` between the parentheses of the list `node`.
///
/// # Errors
/// Returns [`Refusal::SyntaxError`] when a parenthesis is missing.
pub fn replace_items(
    node: &SyntaxNode,
    source: &str,
    items: &[Item],
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let own = |kind| {
        node.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(move |token| token.kind() == kind)
    };
    let open = own(L_PAREN).next().ok_or(Refusal::SyntaxError)?;
    let close = own(R_PAREN).last().ok_or(Refusal::SyntaxError)?;
    let list = List::of(node).ok_or(Refusal::SyntaxError)?;
    let inside = TextRange::new(open.text_range().end(), close.text_range().start());
    let text = written(source, &list, inside, items);
    edits.replace(inside, text);
    Ok(())
}

fn written(source: &str, list: &List, inside: TextRange, items: &[Item]) -> String {
    let slice = |start, end| &source[TextRange::new(start, end)];
    if list.is_empty() {
        // A comment in an empty list stays before what is added.
        let kept = slice(inside.start(), inside.end());
        if items.is_empty() || kept.trim().is_empty() {
            return joined(items);
        }
        return format!("{} {}", kept.trim_end_matches([' ', '\t']), joined(items));
    }
    let lead = slice(inside.start(), list.item(0).start());
    let gaps: Vec<Gap<'_>> = (0..list.len())
        .map(|index| {
            let end = if index + 1 < list.len() {
                list.item(index + 1).start()
            } else {
                inside.end()
            };
            gap(slice(list.item(index).end(), end))
        })
        .collect();
    let last = gaps.len() - 1;
    // Another item is separated as the last two are, and by a line break
    // where the only one stands on a line of its own.
    let more = match last.checked_sub(1) {
        Some(previous) => gaps[previous].space,
        None if lead.contains('\n') && lead.trim().is_empty() => lead,
        None => " ",
    };
    let mut text = if items.is_empty() && lead.trim().is_empty() {
        String::new()
    } else {
        lead.to_owned()
    };
    for (place, item) in items.iter().enumerate() {
        text.push_str(&item.text);
        let end = place + 1 == items.len();
        if !end || gaps[last].comma {
            text.push(',');
        }
        let note = item.old.map_or("", |old| gaps[old].note.as_str());
        text.push_str(note);
        let space = match (end, place < last) {
            (true, _) => gaps[last].space,
            (false, true) => gaps[place].space,
            (false, false) => more,
        };
        let hides_rest = note
            .rsplit('\n')
            .next()
            .is_some_and(|line| line.contains("//"));
        if hides_rest && !space.contains('\n') {
            text.push_str(vlie_formatter::line_ending(source));
        }
        text.push_str(space);
    }
    text
}

fn joined(items: &[Item]) -> String {
    let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
    texts.join(", ")
}
