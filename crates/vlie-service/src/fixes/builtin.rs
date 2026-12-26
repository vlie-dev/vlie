// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in quick-fix and source-action providers for imports and batch fixes.

use rowan::TextRange;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_salsa::{Db, SourceFile};

use super::{
    ActionKind, FixData, FixProvider, QuickFixContext, batch, indices, missing_imports,
    removable_imports, transaction_of,
};
use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::{Changes, ImportBlock, organized_edit};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Import a type an unresolved name names (REQ-8770), in Java and Kotlin.
pub(super) struct AddImport;

impl FixProvider for AddImport {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(
            data,
            FixData::AddImport { .. } | FixData::QualifyName { .. }
        )
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::UnresolvedTypeRef,
            DiagnosticKind::UnresolvedQualifierSegment,
            DiagnosticKind::KUnresolvedTypeRef,
            DiagnosticKind::KUnresolvedReference,
        ]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, data: &FixData) -> SmolStr {
        match data {
            FixData::AddImport { fqn } => format_smolstr!("add-import:{fqn}"),
            FixData::QualifyName { fqn, .. } => format_smolstr!("add-import:qualify:{fqn}"),
            _ => SmolStr::new_static("add-import"),
        }
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        // An unresolved qualifier such as `Paths` in `Paths.get()` names a
        // type an import brings in; a dotted one is a package path.
        let Some(name) = diagnostic.args.first().filter(|name| !name.contains('.')) else {
            return Vec::new();
        };
        let (db, file) = context.file();
        let qualify_range = {
            let content = file.content(db);
            let start: usize = diagnostic.range.start().into();
            let end: usize = diagnostic.range.end().into();
            if content.get(start..end) == Some(name.as_str()) {
                diagnostic.range
            } else if content
                .get(start..end)
                .is_some_and(|slice| slice.starts_with(name.as_str()))
            {
                TextRange::new(
                    diagnostic.range.start(),
                    diagnostic.range.start() + rowan::TextSize::of(name.as_str()),
                )
            } else {
                diagnostic.range
            }
        };
        context
            .choices(diagnostic, name)
            .iter()
            .map(|(fqn, qualify)| {
                if *qualify {
                    let title = format!("Qualify as '{fqn}'");
                    let fix = FixData::QualifyName {
                        fqn: fqn.clone(),
                        start: qualify_range.start().into(),
                        end: qualify_range.end().into(),
                    };
                    (title, fix)
                } else {
                    (
                        format!("Import '{fqn}'"),
                        FixData::AddImport { fqn: fqn.clone() },
                    )
                }
            })
            .collect()
    }
}

/// Remove an import nothing uses, in Java (J50001, REQ-8771) and Kotlin
/// (K50001, REQ-9930).
pub(super) struct RemoveImport;

impl FixProvider for RemoveImport {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::RemoveImport { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport, DiagnosticKind::KUnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("remove-import")
    }

    fn offer(
        &self,
        _: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let path = diagnostic.args.first().cloned().unwrap_or_default();
        vec![(
            format!("Remove unused import '{path}'"),
            FixData::RemoveImport {
                start: diagnostic.range.start().into(),
                end: diagnostic.range.end().into(),
            },
        )]
    }
}

/// Organize the import block, remove its unused imports (REQ-9931) and, in
/// Java, add the unambiguous missing ones and apply the on-demand
/// thresholds.
pub(super) struct OrganizeImports;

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
        db: &dyn Db,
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
        db: &dyn Db,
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
pub(super) struct FixAll;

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
        db: &dyn Db,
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
        db: &dyn Db,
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
