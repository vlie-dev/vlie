// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::OnceCell;

use vlie_common::{ContentHash, FileId};
use vlie_salsa::{Db, SourceFile};

use super::{TextEdit, TransactionError, checked_apply, syntax_errors};

/// One source snapshot for validating edits or alternative edits to a file.
pub(crate) struct FileValidator<'a> {
    db: &'a dyn Db,
    file: FileId,
    source: SourceFile,
    errors: OnceCell<usize>,
    hash: OnceCell<ContentHash>,
}

impl<'a> FileValidator<'a> {
    pub(crate) fn new(db: &'a dyn Db, file: FileId) -> Result<Self, TransactionError> {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        Ok(Self {
            db,
            file,
            source,
            errors: OnceCell::new(),
            hash: OnceCell::new(),
        })
    }

    pub(crate) fn content_hash(&self) -> ContentHash {
        *self
            .hash
            .get_or_init(|| ContentHash::of(self.source.content(self.db)))
    }

    pub(crate) fn original_errors(&self) -> usize {
        *self.errors.get_or_init(|| {
            vlie_parser::queries::full_cst(self.db, self.source)
                .errors
                .len()
        })
    }

    pub(crate) fn validate(&self, edits: &mut Vec<TextEdit>) -> Result<(), TransactionError> {
        self.validate_with_syntax(edits, true)
    }

    pub(crate) fn validate_with_syntax(
        &self,
        edits: &mut Vec<TextEdit>,
        syntax: bool,
    ) -> Result<(), TransactionError> {
        edits.sort_by_key(|e| (e.range.start(), e.range.end()));
        edits.dedup();
        for pair in edits.windows(2) {
            if pair[0].overlaps(&pair[1]) {
                return Err(TransactionError::Overlap {
                    file: self.file,
                    first: pair[0].range,
                    second: pair[1].range,
                });
            }
        }
        let patched = checked_apply(self.source.content(self.db), edits)
            .ok_or(TransactionError::StaleContent(self.file))?;
        if syntax
            && syntax_errors(
                self.source.path(self.db),
                &patched,
                self.source.language(self.db),
            ) > self.original_errors()
        {
            return Err(TransactionError::BreaksSyntax(self.file));
        }
        Ok(())
    }
}
