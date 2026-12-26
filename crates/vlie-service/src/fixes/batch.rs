// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coalesce sole quick fixes into a validated source action.

use vlie_common::Diagnostic;
use vlie_salsa::{Db, SourceFile};

use super::{
    ActionKind, FixData, FixProvider, SourceContext, actions_of, compute_with, indices,
    quick_fix_allowed,
};
use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::ImportBlock;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// The only fix each of `shown` offers, for the diagnostics that offer
/// exactly one, which needs no choice from the user (REQ-9932).
pub(super) fn sole_fixes(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    shown: &[Diagnostic],
) -> Vec<FixData> {
    let quick_fix = |kind| kind == ActionKind::QuickFix;
    // Quick fixes order no imports, so no layout is read.
    let source = SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    };
    actions_of(registry, db, file, None, shown, &source, &quick_fix)
        .into_iter()
        .filter(|action| action.preferred)
        .map(|action| action.data)
        .collect()
}

/// Validate each member against the registry and combine its edits.
pub(super) fn compute(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    fixes: &[FixData],
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let mut transaction = RefactoringTransaction::new("Fix all");
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let mut sites = Vec::new();
    for fix in fixes {
        if !quick_fix_allowed(registry, db, file, fix) {
            return Err(TransactionError::StaleContent(id));
        }
        match fix {
            FixData::AddImport { fqn } => add.push(fqn.clone()),
            FixData::RemoveImport { start, end } => remove.push((*start, *end)),
            FixData::QualifyName { .. } => sites.push(fix.clone()),
            FixData::ReplaceText { .. } => {
                sites.push(crate::replace_text::take_import(fix, &mut add));
            }
            // Only quick fixes can be part of a diagnostic batch.
            FixData::OrganizeImports { .. }
            | FixData::FixAll { .. }
            | FixData::ExtractLocal { .. }
            | FixData::AddOverride { .. }
            | FixData::ExpandOnDemandImport { .. }
            | FixData::ExpandStaticImport { .. }
            | FixData::Refactoring { .. } => return Err(TransactionError::StaleContent(id)),
        }
    }
    if !add.is_empty() || !remove.is_empty() {
        let block = ImportBlock::of(db, file);
        if let Some((range, text)) = block.edit(
            file.content(db),
            &indices(&block, &remove),
            &add,
            options.imports,
        ) {
            let (range, text) = crate::formatting::normalize_generated_edit(
                file.content(db),
                range,
                text,
                file.language(db),
                options,
            );
            transaction.edit(db, id, range, text)?;
        }
    }
    for site in &sites {
        let mut candidate = compute_with(registry, db, file, site, options)?;
        let [change] = candidate.file_edits.as_mut_slice() else {
            return Err(TransactionError::StaleContent(id));
        };
        if change.file != id
            || !candidate.creates.is_empty()
            || !candidate.deletes.is_empty()
            || !candidate.moves.is_empty()
        {
            return Err(TransactionError::StaleContent(id));
        }
        if let Some(accepted) = transaction.file_edits.first_mut() {
            if !change
                .edits
                .iter()
                .any(|edit| accepted.edits.iter().any(|e| e.overlaps(edit)))
            {
                accepted.edits.append(&mut change.edits);
            }
        } else {
            transaction.file_edits = candidate.file_edits;
        }
    }
    if transaction.is_empty() {
        return Err(TransactionError::StaleContent(id));
    }
    transaction.validate(db)
}
