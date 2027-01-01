// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code actions (SPC-0370): the fixes the analysis's diagnostics offer, and
//! the edits that apply them.
//!
//! An action comes back with the data that names its fix and no edit, so
//! listing actions costs a search, and `compute_fix` computes the edit, as
//! a validated transaction (ADR-0454), when the editor applies one. The
//! service doesn't run the analysis, so each caller passes the diagnostics
//! that overlap the range it asks about. A refactoring can declare options,
//! whose answers its data carries to `compute_fix`.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
#[cfg(test)]
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{SourceFile, VlieDatabase};

mod batch;
mod builtin;
mod compute;
mod correspond;
mod import;
mod organize;
mod qualify;
mod quick;
mod registry;

pub use vlie_ide_edit::fix_api::{
    ActionAnchor, ActionKind, Answers, CodeAction, FixData, FixProvider, LanguageLevel, OptionKind,
    QuickFixContext, RefactoringOption, check_identifier, checked, lowered_expr_in_file, options,
    supports,
};

pub use batch::{
    AnalyzedDiagnostics, FixedFile, FixpointOptions, FixpointResult, FixpointTarget, run_fixpoint,
    set_overlay,
};
use builtin::{AddImport, RemoveImport};
pub use compute::{compute_fix, compute_fix_with_options};
use compute::{compute_with, quick_fix_allowed, quick_owner};
pub use organize::organized_text;
use organize::{missing_imports, removable_imports};
pub use quick::{ResolvedFix, resolve_quick_fixes};
pub use registry::{FixRegistry, Listing, code_actions, code_actions_with_options};
use registry::{SourceContext, actions_of, quick_actions};

use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::{Changes, ImportBlock, organized_edit};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Every fix the server offers. Adding a fix adds one provider here.
static PROVIDERS: &[&dyn FixProvider] = &[
    &AddImport,
    &RemoveImport,
    &OrganizeImports,
    &FixAll,
    &crate::add_override::AddOverride,
    &crate::replace_text::ReplaceText,
    &crate::imports::expand::ExpandOnDemandImport,
    &crate::imports::expand::ExpandStaticImport,
    &vlie_ide_extract_local::refactor::ExtractLocal,
    &vlie_ide_parameter_edits::change_signature::RemoveParameter,
    &vlie_ide_parameter_edits::change_signature::MoveParameter,
    &vlie_ide_change_signature::refactor_signature::ChangeSignature,
];

/// The ranges of the imports the unused-import diagnostics of `shown`
/// report.
fn unused_imports(shown: &[Diagnostic]) -> Vec<(u32, u32)> {
    shown
        .iter()
        .filter(|d| RemoveImport.codes().contains(&d.kind))
        .map(|d| (d.range.start().into(), d.range.end().into()))
        .collect()
}

/// The indices, in `block`, of the imports at `ranges`.
fn indices(block: &ImportBlock, ranges: &[(u32, u32)]) -> Vec<usize> {
    ranges
        .iter()
        .filter(|(start, end)| start <= end)
        .filter_map(|&(start, end)| block.at(TextRange::new(start.into(), end.into())))
        .collect()
}

/// The transaction titled `label` that makes `edit` to `file`, normalizing
/// generated edits through `vlie-formatter` (`SPC-0370`, `SPC-0340`), or a
/// stale content error when there's no edit to make.
fn transaction_of(
    db: &VlieDatabase,
    file: SourceFile,
    label: &str,
    edit: Option<(TextRange, String)>,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let (range, text) = edit.ok_or(TransactionError::StaleContent(id))?;
    let (range, text) = crate::formatting::normalize_generated_edit(
        file.content(db),
        range,
        text,
        file.language(db),
        options,
    );
    let mut transaction = RefactoringTransaction::new(label);
    transaction.edit(db, id, range, text)?;
    transaction.validate(db)
}

/// Organize the import block, remove its unused imports (REQ-9931) and, in
/// Java, add the unambiguous missing ones and apply the on-demand
/// thresholds.
struct OrganizeImports;

impl FixProvider for OrganizeImports {
    fn kind(&self) -> ActionKind {
        ActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("organize-imports")
    }

    fn offer_file(
        &self,
        _registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        shown: &[Diagnostic],
        layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let block = ImportBlock::of(db, file);
        let remove = removable_imports(shown);
        let missing = missing_imports(db, file, &block, shown);
        let changes = Changes {
            remove: &indices(&block, &remove),
            add: &missing.add,
            thresholds: missing.complete,
        };
        // An organized block offers nothing, because an editor runs this on
        // every save.
        match organized_edit(db, file, &block, &changes, layout()) {
            Some(_) => vec![(
                "Organize imports".to_owned(),
                FixData::OrganizeImports {
                    remove,
                    add: missing.add,
                    thresholds: missing.complete,
                },
            )],
            None => Vec::new(),
        }
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::OrganizeImports {
            remove,
            add,
            thresholds,
        } = data
        else {
            return None;
        };
        let block = ImportBlock::of(db, file);
        let changes = Changes {
            remove: &indices(&block, remove),
            add,
            thresholds: *thresholds,
        };
        let edit = organized_edit(db, file, &block, &changes, options.imports);
        Some(transaction_of(db, file, "Organize imports", edit, options))
    }
}

/// Apply sole quick fixes together, coalescing import changes before adding site edits.
struct FixAll;

impl FixProvider for FixAll {
    fn kind(&self) -> ActionKind {
        ActionKind::FixAll
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("fix-all")
    }

    fn offer_file(
        &self,
        registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        shown: &[Diagnostic],
        _layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let fixes = batch::sole_fixes(registry, db, file, shown);
        if fixes.is_empty() {
            return Vec::new();
        }
        vec![("Fix all".to_owned(), FixData::FixAll { fixes })]
    }

    fn compute(
        &self,
        registry: &[&dyn FixProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::FixAll { fixes } = data else {
            return None;
        };
        Some(batch::compute(registry, db, file, fixes, options))
    }
}

/// The qualified names of the types named `name` that `file` can import.
#[cfg(test)]
fn import_candidates(db: &VlieDatabase, file: SourceFile, name: &str) -> Vec<SmolStr> {
    let kind = if file.language(db).is_kotlin() {
        DiagnosticKind::KUnresolvedTypeRef
    } else {
        DiagnosticKind::UnresolvedTypeRef
    };
    import::import_candidates(db, file, None, kind, TextRange::default(), name)
        .into_iter()
        .map(|candidate| candidate.fqn)
        .collect()
}

#[cfg(test)]
mod harness;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod options_tests;
#[cfg(test)]
mod tests;
