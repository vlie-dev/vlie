// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve code actions against the current compilation and file.

use std::borrow::Cow;

use smol_str::SmolStr;
use vlie_salsa::{SourceFile, VlieDatabase};

use super::options::checked;
use super::registry::declared_options;
use super::{CodeActionData, CodeActionProvider, LanguageLevel, PROVIDERS, diagnostic, supports};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// The transaction that applies the fix `data` to `file`, validated
/// against its current text (ADR-0454). Generated text follows `options`,
/// the settings resolved for `file`.
pub fn compute_code_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_with(PROVIDERS, db, file, data, options)
}

/// The transaction that applies the fix `data` to `file` with stringly typed
/// `refactor_options` (`key=value` pairs validated by the owning provider),
/// validated against its current text.
///
/// # Errors
///
/// Returns [`TransactionError`] when the target is stale or invalid, an option
/// is unsupported or malformed, or the resulting edits fail validation.
pub fn compute_code_action_with_options(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    compute_with_options(PROVIDERS, db, file, data, options, refactor_options)
}

/// [`compute_code_action`] over `providers`.
pub(super) fn compute_with(
    providers: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_with_options(providers, db, file, data, options, &[])
}

fn compute_with_options(
    providers: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    let level = LanguageLevel::of_file(db, file);
    let stale = || TransactionError::StaleContent(file.file_id(db));
    if data.kind() == super::CodeActionKind::QuickFix {
        let provider = quick_owner(providers, data).ok_or_else(stale)?;
        if !supports(provider, file.language(db), level) {
            return Err(stale());
        }
        if let Some((key, _)) = refactor_options.first() {
            return Err(TransactionError::InvalidOption {
                key: SmolStr::from(key),
                reason: format!(
                    "action `{}` does not accept option `{key}`",
                    provider.id(data)
                ),
            });
        }
        return diagnostic::compute(db, file, data, options);
    }
    let mut data = Cow::Borrowed(data);
    let declared = declared_options(providers, db, file, &data);
    if !declared.is_empty()
        && let Some(answers) = data.answers()
    {
        let answers = checked(db, file, &declared, answers)?;
        data.to_mut().set_answers(answers);
    }
    providers
        .iter()
        .filter(|provider| supports(**provider, file.language(db), level))
        .find_map(|provider| {
            provider.compute_with_options(providers, db, file, &data, options, refactor_options)
        })
        .unwrap_or_else(|| Err(stale()))
}

/// The sole registered owner of `quickfix` code action data, regardless of eligibility.
pub(super) fn quick_owner<'a>(
    providers: &[&'a dyn CodeActionProvider],
    data: &CodeActionData,
) -> Option<&'a dyn CodeActionProvider> {
    let mut owners = providers
        .iter()
        .copied()
        .filter(|provider| provider.handles_diagnostic_code_action(data));
    let owner = owners.next()?;
    owners.next().is_none().then_some(owner)
}

pub(super) fn diagnostic_code_action_allowed(
    providers: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
) -> bool {
    quick_owner(providers, data).is_some_and(|provider| {
        supports(
            provider,
            file.language(db),
            LanguageLevel::of_file(db, file),
        )
    })
}
