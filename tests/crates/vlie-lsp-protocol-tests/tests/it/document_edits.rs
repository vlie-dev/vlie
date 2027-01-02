// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A notification's changes as one update of the text.

use gen_lsp_types::{
    Position, Range, TextDocumentContentChangeEvent, TextDocumentContentChangePartial,
    TextDocumentContentChangeWholeDocument,
};
use vlie_lsp_protocol::document_edits::{ContentUpdate, coalesce_changes};
use vlie_lsp_protocol::position::Encoding;

/// A change of `start..end`, each a line and a character.
fn ranged(start: (u32, u32), end: (u32, u32), text: &str) -> TextDocumentContentChangeEvent {
    let at = |(line, character)| Position { line, character };
    let range = Range {
        start: at(start),
        end: at(end),
    };
    TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
        TextDocumentContentChangePartial::new(range, None, text.to_owned()),
    )
}

/// A change of the characters `start..end` of the first line.
fn partial(start: u32, end: u32, text: &str) -> TextDocumentContentChangeEvent {
    ranged((0, start), (0, end), text)
}

fn whole(text: &str) -> TextDocumentContentChangeEvent {
    TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
        TextDocumentContentChangeWholeDocument {
            text: text.to_owned(),
        },
    )
}

fn edit(range: std::ops::Range<u32>, inserted: &str) -> ContentUpdate {
    ContentUpdate::Edit {
        range,
        inserted: inserted.to_owned(),
    }
}

fn replace(text: &str) -> ContentUpdate {
    ContentUpdate::Replace(text.to_owned())
}

/// Every pair and triple of small changes, in any order and overlap, reduces
/// to an edit that turns the original into the text the changes give one by
/// one, with no unchanged character at either end.
#[test]
fn a_batch_of_changes_reduces_to_one_edit() {
    const ORIGINAL: &str = "abcdef";
    let mut choices = Vec::new();
    for start in 0..=6 {
        for end in start..=6 {
            for text in ["", "x", "cd"] {
                choices.push((start, end, text));
            }
        }
    }
    let check = |batch: &[(u32, u32, &str)]| {
        let mut expected = ORIGINAL.to_owned();
        for &(start, end, text) in batch {
            let end = (end as usize).min(expected.len());
            expected.replace_range((start as usize).min(end)..end, text);
        }
        let changes = batch.iter().map(|&(s, e, t)| partial(s, e, t)).collect();
        match coalesce_changes(Encoding::Utf8, ORIGINAL, changes).unwrap() {
            ContentUpdate::Edit { range, inserted } => {
                let range = range.start as usize..range.end as usize;
                let replaced = &ORIGINAL[range.clone()];
                let first = replaced.chars().next().zip(inserted.chars().next());
                let last = replaced.chars().last().zip(inserted.chars().last());
                assert!(first.is_none_or(|(a, b)| a != b), "{batch:?}");
                assert!(last.is_none_or(|(a, b)| a != b), "{batch:?}");
                let mut edited = ORIGINAL.to_owned();
                edited.replace_range(range, &inserted);
                assert_eq!(edited, expected, "{batch:?}");
                assert_ne!(expected, ORIGINAL, "{batch:?}");
            }
            ContentUpdate::Replace(text) => {
                assert_eq!(text, expected, "{batch:?}");
                assert_eq!(expected, ORIGINAL, "{batch:?}");
            }
        }
    };
    for &first in &choices {
        check(&[first]);
        for &second in &choices {
            check(&[first, second]);
            for &third in choices.iter().step_by(7) {
                check(&[first, second, third]);
            }
        }
    }
}

/// The edit runs from the first changed byte to the last, whatever order and
/// overlap the changes come in.
#[test]
fn the_coalesced_edit_spans_only_changed_bytes() {
    for (case, changes, expected) in [
        (
            "overlapping",
            vec![partial(1, 3, "XY"), partial(2, 4, "Z")],
            edit(1..4, "XZ"),
        ),
        (
            "the later change earlier in the text",
            vec![partial(4, 5, "E"), partial(1, 2, "B")],
            edit(1..5, "BcdE"),
        ),
        (
            "an unchanged replacement far from the change",
            vec![partial(0, 1, "a"), partial(4, 5, "E")],
            edit(4..5, "E"),
        ),
        (
            "a reverted change before the one that stays",
            vec![partial(0, 1, "z"), partial(4, 5, "E"), partial(0, 1, "a")],
            edit(4..5, "E"),
        ),
        (
            "one change with unchanged ends",
            vec![partial(1, 4, "bXd")],
            edit(2..3, "X"),
        ),
        ("an insertion", vec![partial(6, 6, "g")], edit(6..6, "g")),
        ("a deletion", vec![partial(0, 2, "")], edit(0..2, "")),
    ] {
        let update = coalesce_changes(Encoding::Utf8, "abcdef", changes);
        assert_eq!(update, Some(expected), "{case}");
    }
}

/// An insertion of a character that stands on both sides is placed once: the
/// shared start and the shared end can't claim the same character.
#[test]
fn repeated_characters_are_trimmed_once() {
    for (original, change, expected) in [
        ("aaa", partial(0, 3, "aa"), edit(2..3, "")),
        ("aa", partial(0, 2, "aaa"), edit(2..2, "a")),
        ("aba", partial(0, 3, "aa"), edit(1..2, "")),
    ] {
        let update = coalesce_changes(Encoding::Utf8, original, vec![change]);
        assert_eq!(update, Some(expected), "{original}");
    }
}

/// Characters that share bytes aren't the same: `é` and `è` differ in their
/// second byte, and `é` and `ĩ` share it. The edit holds whole characters.
#[test]
fn an_edit_never_splits_a_character() {
    for (original, inserted, expected) in [
        ("é", "è", edit(0..2, "è")),
        ("é", "ĩ", edit(0..2, "ĩ")),
        ("a😀b", "a😁b", edit(1..5, "😁")),
        ("aéb", "aéxb", edit(3..3, "x")),
    ] {
        let end = original.len() as u32;
        let changes = vec![partial(0, end, inserted)];
        let update = coalesce_changes(Encoding::Utf8, original, changes);
        assert_eq!(update, Some(expected), "{original} to {inserted}");
    }
}

#[test]
fn an_empty_batch_or_a_whole_document_change_has_no_single_edit() {
    for (case, changes, text) in [
        ("empty", vec![], "ab"),
        ("whole alone", vec![whole("cd")], "cd"),
        ("whole to the same text", vec![whole("ab")], "ab"),
        (
            "whole between ranged changes",
            vec![partial(0, 1, "x"), whole("cd"), partial(0, 0, "y")],
            "ycd",
        ),
        (
            "whole last",
            vec![partial(0, 2, ""), whole("longer text")],
            "longer text",
        ),
        (
            "whole twice",
            vec![whole("first"), whole("second"), partial(6, 6, "!")],
            "second!",
        ),
    ] {
        let update = coalesce_changes(Encoding::Utf8, "ab", changes);
        assert_eq!(update, Some(replace(text)), "{case}");
    }
}

/// A batch that leaves the text as it was has no edit to give.
#[test]
fn changes_without_effect_give_the_text_back() {
    for changes in [
        vec![partial(0, 1, "a")],
        vec![partial(1, 1, "")],
        vec![partial(0, 1, "x"), partial(0, 1, "a")],
        vec![partial(2, 2, "cd"), partial(2, 4, "")],
    ] {
        let update = coalesce_changes(Encoding::Utf8, "ab", changes.clone());
        assert_eq!(update, Some(replace("ab")), "{changes:?}");
    }
}

/// A position counts the units of the negotiated encoding, here after `😀`,
/// four bytes, two UTF-16 units and one scalar value.
#[test]
fn positions_are_read_in_the_negotiated_encoding() {
    for (encoding, x) in [
        (Encoding::Utf8, 4),
        (Encoding::Utf16, 2),
        (Encoding::Utf32, 1),
    ] {
        let one = coalesce_changes(encoding, "😀x", vec![partial(x, x + 1, "y")]);
        assert_eq!(one, Some(edit(4..5, "y")), "{encoding:?}");
        let batch = vec![partial(x + 1, x + 1, "z"), partial(x, x + 1, "y")];
        let two = coalesce_changes(encoding, "😀x", batch);
        assert_eq!(two, Some(edit(4..5, "yz")), "{encoding:?}");
    }
}

/// Each change is read against the text the earlier ones left, so its lines
/// are that text's.
#[test]
fn a_later_change_sees_the_lines_the_earlier_one_made() {
    let batch = vec![
        ranged((0, 1), (0, 1), "\r\n\n"),
        ranged((2, 0), (2, 1), "B"),
    ];
    let update = coalesce_changes(Encoding::Utf16, "ab", batch);
    assert_eq!(update, Some(edit(1..2, "\r\n\nB")));
}

/// A range that ends before it starts is no range, alone or after changes
/// that are good.
#[test]
fn a_reversed_range_refuses_the_batch() {
    for reversed in [partial(1, 0, "x"), ranged((1, 0), (0, 9), "x")] {
        for batch in [
            vec![reversed.clone()],
            vec![partial(0, 0, "a"), reversed.clone()],
            vec![whole("text"), reversed],
        ] {
            let update = coalesce_changes(Encoding::Utf8, "ab\ncd", batch.clone());
            assert_eq!(update, None, "{batch:?}");
        }
    }
}

/// Positions past a line or the text stand at its end.
#[test]
fn positions_past_the_end_reach_the_end() {
    for (start, end, expected) in [
        ((0, 1), (0, 99), edit(1..2, "x")),
        ((1, 1), (9, 0), edit(4..5, "x")),
        ((9, 0), (9, 9), edit(5..5, "x")),
    ] {
        let changes = vec![ranged(start, end, "x")];
        let update = coalesce_changes(Encoding::Utf16, "ab\ncd", changes);
        assert_eq!(update, Some(expected), "{start:?}..{end:?}");
    }
}
