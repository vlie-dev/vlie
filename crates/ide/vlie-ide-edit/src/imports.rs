// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validated transactions and code actions for imports.

use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

pub mod expand;
pub use vlie_ide_source_generation::imports::*;

/// The transaction that imports `fqn` into `file` at its place in the
/// block's order, validated against its current text (ADR-0454), as
/// completion and the add-import fix send it, with the text laid out by
/// `options`.
pub fn import_transaction(
    db: &dyn Db,
    file: SourceFile,
    fqn: &str,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let block = ImportBlock::of(db, file);
    let mut transaction = RefactoringTransaction::new(format!("Import '{fqn}'"));
    if let Some((range, text)) = block.add_one(file.content(db), &SmolStr::new(fqn), options) {
        transaction.edit(db, file.file_id(db), range, text)?;
    }
    transaction.validate(db)
}

