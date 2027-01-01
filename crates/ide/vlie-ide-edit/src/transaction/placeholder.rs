// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parts of a transaction's new text that hold an option's value
//! (SPC-0350).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;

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
