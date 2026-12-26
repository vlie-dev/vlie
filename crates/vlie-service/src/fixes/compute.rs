// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve code actions against the current compilation and file.

use std::borrow::Cow;

use vlie_salsa::{Db, SourceFile};

use super::options::checked;
use super::registry::declared_options;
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
    let stale = || TransactionError::StaleContent(file.file_id(db));
    if data.kind() == super::ActionKind::QuickFix {
        let provider = quick_owner(providers, data).ok_or_else(stale)?;
        if !supports(provider, file.language(db), level) {
            return Err(stale());
        }
        return quick::compute(db, file, data, options);
    }
    let mut data = Cow::Borrowed(data);
    let declared = declared_options(providers, db, file, &data);
    if let Some(answers) = data.answers() {
        let answers = checked(db, file, &declared, answers)?;
        data.to_mut().set_answers(answers);
    }
    providers
        .iter()
        .filter(|provider| supports(**provider, file.language(db), level))
        .find_map(|provider| provider.compute(providers, db, file, &data, options))
        .unwrap_or_else(|| Err(stale()))
}

/// The sole registered owner of quick-fix data, regardless of eligibility.
pub(super) fn quick_owner<'a>(
    providers: &[&'a dyn FixProvider],
    data: &FixData,
) -> Option<&'a dyn FixProvider> {
    let mut owners = providers
        .iter()
        .copied()
        .filter(|provider| provider.handles_quick_fix(data));
    let owner = owners.next()?;
    owners.next().is_none().then_some(owner)
}

pub(super) fn quick_fix_allowed(
    providers: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
) -> bool {
    quick_owner(providers, data).is_some_and(|provider| {
        supports(
            provider,
            file.language(db),
            LanguageLevel::of_file(db, file),
        )
    })
}
