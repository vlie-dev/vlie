// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits of one file while calls inside arguments of other calls are
//! rewritten: an outer edit takes the inner ones it covers with it.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};

/// The edits made so far, none overlapping another.
#[derive(Default)]
pub(in crate::refactor) struct Edits {
    /// The new texts by the start and end of what they replace.
    edits: BTreeMap<(TextSize, TextSize), String>,
}

impl Edits {
    fn inside(&self, range: TextRange) -> impl Iterator<Item = (&(TextSize, TextSize), &String)> {
        self.edits
            .range((range.start(), range.start())..=(range.end(), range.end()))
            .filter(move |((_, end), _)| *end <= range.end())
    }

    /// The text of `range` of `source` once the edits inside it are made.
    pub(in crate::refactor) fn text(&self, source: &str, range: TextRange) -> String {
        let mut text = String::new();
        let mut from = range.start();
        for (&(start, end), new) in self.inside(range) {
            text.push_str(&source[TextRange::new(from, start)]);
            text.push_str(new);
            from = end;
        }
        text.push_str(&source[TextRange::new(from, range.end())]);
        text
    }

    /// Put `text` in place of `range`, in place of the edits inside it too.
    pub(in crate::refactor) fn replace(&mut self, range: TextRange, text: impl Into<String>) {
        let inside: Vec<_> = self.inside(range).map(|(&edited, _)| edited).collect();
        for edited in inside {
            self.edits.remove(&edited);
        }
        self.edits.insert((range.start(), range.end()), text.into());
    }

    /// Insert `text` at `offset`, after what is inserted there already.
    pub(in crate::refactor) fn insert(&mut self, offset: TextSize, text: &str) {
        self.edits
            .entry((offset, offset))
            .or_default()
            .push_str(text);
    }

    /// Trade the texts of each pair of ranges.
    pub(in crate::refactor) fn swap(&mut self, source: &str, pairs: &[(TextRange, TextRange)]) {
        for &(left, right) in pairs {
            let (from_left, from_right) = (self.text(source, left), self.text(source, right));
            self.replace(left, from_right);
            self.replace(right, from_left);
        }
    }

    /// The edits in the order of the text, each a range and its new text.
    pub(in crate::refactor) fn into_edits(self) -> Vec<(TextRange, String)> {
        self.edits
            .into_iter()
            .map(|((start, end), text)| (TextRange::new(start, end), text))
            .collect()
    }
}
