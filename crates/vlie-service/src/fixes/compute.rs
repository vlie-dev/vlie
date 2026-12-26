// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve code actions against the current compilation and file.

use vlie_salsa::{Db, SourceFile};

use super::{FixData, FixProvider, LanguageLevel, PROVIDERS, quick, supports};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// The transaction that applies the fix `data` to `file`, validated
/// against its current text (ADR-0454). Generated text follows `options`,
/// the settings resolved for `file`.
pub fn compute_fix(
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_with(PROVIDERS, db, file, data, options)
}

/// [`compute_fix`] over `providers`.
pub(super) fn compute_with(
    providers: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let level = LanguageLevel::of_file(db, file);
    providers
        .iter()
        .filter(|provider| supports(**provider, file.language(db), level))
        .find_map(|provider| {
            if provider.handles_quick_fix(data) {
                Some(quick::compute(db, file, data, options))
            } else {
                provider.compute(db, file, data, options)
            }
        })
        .unwrap_or(Err(TransactionError::StaleContent(file.file_id(db))))
}

pub(super) fn quick_fix_allowed(db: &dyn Db, file: SourceFile, data: &FixData) -> bool {
    let level = LanguageLevel::of_file(db, file);
    PROVIDERS.iter().any(|provider| {
        provider.handles_quick_fix(data) && supports(*provider, file.language(db), level)
    })
}
