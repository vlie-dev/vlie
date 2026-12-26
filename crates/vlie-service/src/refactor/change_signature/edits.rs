// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The edits of one file while calls inside arguments of other calls are
//! rewritten: an outer edit takes the inner ones it covers with it.

use rowan::{TextRange, TextSize};

/// The edits made so far, none overlapping another.
#[derive(Default)]
pub(in crate::refactor) struct Edits {
    edits: Vec<(TextRange, String)>,
}

impl Edits {
    /// The text of `range` of `source` once the edits inside it are made.
    pub(in crate::refactor) fn text(&self, source: &str, range: TextRange) -> String {
        let mut inside: Vec<_> = self
            .edits
            .iter()
            .filter(|(edited, _)| range.contains_range(*edited))
            .collect();
        inside.sort_by_key(|(edited, _)| (edited.start(), edited.end()));
        let mut text = String::new();
        let mut from = range.start();
        for (edited, new) in inside {
            text.push_str(&source[TextRange::new(from, edited.start())]);
            text.push_str(new);
            from = edited.end();
        }
        text.push_str(&source[TextRange::new(from, range.end())]);
        text
    }

    /// Put `text` in place of `range`, in place of the edits inside it too.
    pub(in crate::refactor) fn replace(&mut self, range: TextRange, text: impl Into<String>) {
        self.edits
            .retain(|(edited, _)| !range.contains_range(*edited));
        self.edits.push((range, text.into()));
    }

    /// Insert `text` at `offset`, after what is inserted there already.
    pub(in crate::refactor) fn insert(&mut self, offset: TextSize, text: &str) {
        let at = TextRange::empty(offset);
        match self.edits.iter_mut().find(|(edited, _)| *edited == at) {
            Some((_, inserted)) => inserted.push_str(text),
            None => self.edits.push((at, text.to_owned())),
        }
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
    pub(in crate::refactor) fn into_edits(mut self) -> Vec<(TextRange, String)> {
        self.edits
            .sort_by_key(|(edited, _)| (edited.start(), edited.end()));
        self.edits
    }
}
