// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parts of a transaction's new text that hold an option's value
//! (SPC-0350).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::FileId;

use super::{RefactoringTransaction, TransactionError};

/// A part of an edit's new text that stands for the value of an option the
/// user did not give, for an editor that can let them replace it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    /// The option's key. Placeholders of one key hold the same value.
    pub option: SmolStr,
    /// The file the edit is in.
    pub file: FileId,
    /// The range the edit replaces.
    pub edit: TextRange,
    /// The value's range within the edit's new text.
    pub span: TextRange,
}

impl RefactoringTransaction {
    /// Mark `span` of the new text of the edit that replaces `edit` of
    /// `file` as holding the value of the option `option`.
    pub fn placeholder(
        &mut self,
        option: impl Into<SmolStr>,
        file: FileId,
        edit: TextRange,
        span: TextRange,
    ) {
        self.placeholders.push(Placeholder {
            option: option.into(),
            file,
            edit,
            span,
        });
    }

    /// Every placeholder names an edit and a range of its new text, no two
    /// of one edit overlap, and those of one option hold the same value, as
    /// an editor changes them together.
    pub(super) fn validate_placeholders(&self) -> Result<(), TransactionError> {
        let refused = |why: &str| {
            Err(TransactionError::InvalidTarget(format!(
                "for a placeholder: {why}"
            )))
        };
        let mut values: FxHashMap<&str, &str> = FxHashMap::default();
        let mut spans: Vec<(FileId, TextRange, TextRange)> = Vec::new();
        for mark in &self.placeholders {
            let edit = self
                .file_edits
                .iter()
                .filter(|file_edit| file_edit.file == mark.file)
                .flat_map(|file_edit| &file_edit.edits)
                .find(|edit| edit.range == mark.edit);
            let span = std::ops::Range::<usize>::from(mark.span);
            let Some(value) = edit.and_then(|edit| edit.new_text.get(span)) else {
                return refused("outside the edit");
            };
            if *values.entry(mark.option.as_str()).or_insert(value) != value {
                return refused("unequal values for one option");
            }
            spans.push((mark.file, mark.edit, mark.span));
        }
        spans.sort_by_key(|(file, edit, span)| {
            (*file, edit.start(), edit.end(), span.start(), span.end())
        });
        let overlap = spans.windows(2).any(|pair| {
            let [(file, edit, first), (other_file, other_edit, second)] = pair else {
                return false;
            };
            file == other_file
                && edit == other_edit
                && (second.start() < first.end() || first == second)
        });
        if overlap {
            return refused("overlapping marks");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// A mark: its option, the edit it is in, and its span of the new text.
    type Mark = (&'static str, usize, u32, u32);

    /// Two edits of `ab`, writing `xx-xx` and `y` in place of its letters,
    /// validated with `marks`.
    fn validated(marks: &[Mark]) -> Result<(), TransactionError> {
        let (db, file) = TestDb::single_java("class A {} // ab\n");
        let id = file.file_id(db.db());
        let edits = [
            TextRange::new(14.into(), 15.into()),
            TextRange::new(15.into(), 16.into()),
        ];
        let mut transaction = RefactoringTransaction::new("mark");
        transaction.edit(db.db(), id, edits[0], "xx-xx")?;
        transaction.edit(db.db(), id, edits[1], "y")?;
        for &(option, edit, start, end) in marks {
            let span = TextRange::new(start.into(), end.into());
            transaction.placeholder(option, id, edits[edit], span);
        }
        transaction.validate(db.db()).map(|_| ())
    }

    #[test]
    fn separate_marks_and_equal_values_of_one_option_are_accepted() {
        for marks in [
            &[("a", 0, 0, 2), ("a", 0, 3, 5)][..],
            &[("a", 0, 0, 2), ("b", 0, 2, 3), ("c", 0, 3, 3)],
            &[("a", 0, 0, 1), ("b", 1, 0, 1)],
        ] {
            assert!(validated(marks).is_ok(), "{marks:?}");
        }
    }

    #[test]
    fn marks_that_overlap_differ_or_leave_the_text_are_refused() {
        for marks in [
            &[("a", 0, 0, 2), ("b", 0, 1, 3)][..],
            &[("a", 0, 0, 2), ("a", 0, 0, 2)],
            &[("a", 0, 1, 1), ("b", 0, 1, 1)],
            &[("a", 0, 0, 4), ("b", 0, 1, 2)],
            &[("a", 0, 0, 2), ("a", 0, 2, 4)],
            &[("a", 0, 0, 2), ("a", 1, 0, 1)],
            &[("a", 0, 0, 9)],
        ] {
            assert!(
                matches!(validated(marks), Err(TransactionError::InvalidTarget(_))),
                "{marks:?}"
            );
        }
    }
}
