// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves diagnostic code actions and encodes their proposed workspace edits.

use std::path::Path;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_sync_dispatch::FormatConfigs;

/// Resolve the diagnostic actions together before the check releases its database.
pub fn diagnostic_code_actions<'a>(
    db: &vlie_salsa::VlieDatabase,
    file: vlie_salsa::SourceFile,
    diagnostics: impl ExactSizeIterator<Item = &'a vlie_diagnostics::Diagnostic>,
    options: &vlie_formatter::FormatOptions,
) -> Vec<Vec<serde_json::Value>> {
    let context = vlie_lsp_session::edits::EditContext::default();
    let mut converter = vlie_lsp_session::edits::WorkspaceEditConverter::new(db, &context);
    vlie_ide_code_actions::code_actions::resolve_diagnostic_code_actions(
        db,
        file,
        diagnostics,
        options,
        |tx| serde_json::to_value(converter.convert(tx).ok()?).ok(),
    )
    .into_iter()
    .map(|fixes| {
        fixes
            .into_iter()
            .map(|fix| serde_json::json!({"id": fix.id, "title": fix.title, "edit": fix.edit}))
            .collect()
    })
    .collect()
}

/// Enrich a diagnostic report with encoded actions while its analysis database is live.
pub fn for_report(
    db: &VlieDatabase,
    file: SourceFile,
    path: &Path,
    formats: &FormatConfigs,
    diagnostics: &[&Diagnostic],
) -> Vec<Vec<serde_json::Value>> {
    let options = vlied_format::options_or_default(formats, path, file.language(db));
    let mut actions = diagnostic_code_actions(db, file, diagnostics.iter().copied(), &options);
    if path
        .file_name()
        .is_some_and(|name| name == vlied_output::STDIN_NAME)
    {
        let document = vlie_lsp_protocol::uri::from_path(path).0;
        for fixes in &mut actions {
            vlied_check::diagnostics::name_stdin_edits(fixes, &document);
        }
    }
    actions
}

/// The action enrichment requested by a check output format.
pub fn for_format(
    format: vlie::cli::OutputFormat,
) -> Option<vlied_check::diagnostics::DiagnosticActions> {
    vlied_check::check::computes_fixes(format)
        .then_some(for_report as vlied_check::diagnostics::DiagnosticActions)
}
