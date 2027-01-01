// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in `quickfix` code action providers for imports.

use std::cell::LazyCell;

use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use super::qualify::NameUse;
use super::{CodeActionContext, CodeActionData, CodeActionProvider};

/// Import a type an unresolved name names (REQ-8770), in Java and Kotlin.
pub(super) struct AddImport;

impl CodeActionProvider for AddImport {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(
            data,
            CodeActionData::AddImport { .. } | CodeActionData::QualifyName { .. }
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

    fn id(&self, data: &CodeActionData) -> SmolStr {
        match data {
            CodeActionData::AddImport { fqn } => format_smolstr!("add-import:{fqn}"),
            CodeActionData::QualifyName { fqn, .. } => format_smolstr!("add-import:qualify:{fqn}"),
            _ => SmolStr::new_static("add-import"),
        }
    }

    fn offer(
        &self,
        context: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        // An unresolved qualifier such as `Paths` in `Paths.get()` names a
        // type an import brings in; a dotted one is a package path.
        let Some(name) = diagnostic.args.first().filter(|name| !name.contains('.')) else {
            return Vec::new();
        };
        let (db, file) = context.file();
        let choices = super::diagnostic::diagnostic_code_action_choices(context, diagnostic, name)
            .into_owned();
        // Read only where a candidate has to be qualified.
        let site = LazyCell::new(|| NameUse::find(context.root(), diagnostic.range, name));
        choices
            .into_iter()
            .filter_map(|(fqn, qualify)| {
                if !qualify {
                    return Some((format!("Import '{fqn}'"), CodeActionData::AddImport { fqn }));
                }
                let site = site.as_ref()?;
                if !site.reaches(db, file, context.root(), diagnostic.kind, &fqn) {
                    return None;
                }
                let title = format!("Qualify as '{fqn}'");
                let fix = CodeActionData::QualifyName {
                    fqn,
                    start: site.range.start().into(),
                    end: site.range.end().into(),
                };
                Some((title, fix))
            })
            .collect()
    }
}

/// Remove an import nothing uses, in Java (J50001, REQ-8771) and Kotlin
/// (K50001, REQ-9930).
pub(super) struct RemoveImport;

impl CodeActionProvider for RemoveImport {
    fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool {
        matches!(data, CodeActionData::RemoveImport { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport, DiagnosticKind::KUnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("remove-import")
    }

    fn offer(
        &self,
        _: &mut CodeActionContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        let path = diagnostic.args.first().cloned().unwrap_or_default();
        vec![(
            format!("Remove unused import '{path}'"),
            CodeActionData::RemoveImport {
                start: diagnostic.range.start().into(),
                end: diagnostic.range.end().into(),
            },
        )]
    }
}
