// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic pull request entry points and document result identity.

pub mod workspace;

use async_lsp::ResponseError;
use gen_lsp_types::{
    DocumentDiagnosticReport, DocumentDiagnosticRequest, FullDocumentDiagnosticReport,
    RelatedFullDocumentDiagnosticReport, RelatedUnchangedDocumentDiagnosticReport,
    UnchangedDocumentDiagnosticReport, Uri, WorkspaceDiagnosticRequest,
};
use vlie_salsa::VlieDatabase;

use crate::diagnostics::{FileReport, file_diagnostics};
use crate::executor::on_snapshot_prepared;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use vlie_lsp_delivery::descriptors::descriptor_reports;

use crate::delivery::delivered_views;
use vlie_lsp_delivery::{log_internal_errors, sources};
use vlie_lsp_protocol::registration::DIAGNOSTIC_IDENTIFIER;

/// Whether `path` can match any entry produced by `descriptor_reports`,
/// avoiding compilation-descriptor aggregation on ordinary source pulls.
fn may_have_descriptor_report(
    db: &VlieDatabase,
    path: &std::path::Path,
    stale: &std::collections::BTreeSet<std::path::PathBuf>,
) -> bool {
    let descriptors = (db.availability() >= vlie_salsa::AvailabilityLevel::FullSemantic)
        .then(|| db.compiler_options())
        .flatten()
        .map(|options| options.descriptors(db));
    let has_descriptors = descriptors.is_some_and(|map| !map.is_empty());
    if stale.is_empty() && !has_descriptors {
        return false;
    }
    if stale.contains(path) {
        return true;
    }
    let canonical = vlie_vfs::Vfs::canonical_path(path);
    if stale.contains(&canonical)
        || stale
            .iter()
            .any(|entry| vlie_vfs::Vfs::canonical_path(entry) == canonical)
    {
        return true;
    }
    descriptors.is_some_and(|map| {
        map.values().any(|descriptor| {
            descriptor.as_path() == path
                || descriptor == &canonical
                || vlie_vfs::Vfs::canonical_path(descriptor) == canonical
        })
    })
}

/// The work of a pull of the document `uri` names, taken from `state` when
/// its run starts, so a pull that waited analyzes only what delivery still
/// admits.
fn document_pull(
    state: &ServerState,
    uri: &Uri,
) -> impl FnOnce(&VlieDatabase) -> Option<FileReport> + Send + 'static + use<> {
    let path = uri::to_path(uri);
    let views = path
        .as_ref()
        .and_then(|path| state.workspace.vfs.lookup(path))
        .map(|file| delivered_views(state, file))
        .unwrap_or_default();
    let rendering = state.delivery.rendering;
    let uris = state.uri_mapper();
    let stale = state.delivery.stale.clone();
    let working_sets = state.workspace.working_sets.module_selection();
    move |db| {
        let Some(sources) = sources(db, &views) else {
            // A build descriptor reports its module's compilation
            // (REQ-9997).
            let path = path.as_ref()?;
            if !may_have_descriptor_report(db, path, &stale) {
                return None;
            }
            return descriptor_reports(db, rendering, &stale, &working_sets).take(path);
        };
        let mut report = file_diagnostics(db, &sources, rendering, &uris);
        if let Some(path) = &path
            && may_have_descriptor_report(db, path, &stale)
        {
            descriptor_reports(db, rendering, &stale, &working_sets).merge_into(path, &mut report);
        }
        Some(report)
    }
}

/// Convert `report` into a full or unchanged LSP document diagnostic report
/// compared against `previous`.
pub fn into_document_report(
    report: Option<FileReport>,
    previous: Option<&str>,
) -> DocumentDiagnosticReport {
    let report = report.unwrap_or_else(FileReport::empty);
    if previous == Some(report.result_id.as_str()) {
        return DocumentDiagnosticReport::RelatedUnchangedDocumentDiagnosticReport(
            RelatedUnchangedDocumentDiagnosticReport {
                related_documents: None,
                unchanged_document_diagnostic_report: UnchangedDocumentDiagnosticReport {
                    result_id: report.result_id,
                },
            },
        );
    }
    DocumentDiagnosticReport::RelatedFullDocumentDiagnosticReport(
        RelatedFullDocumentDiagnosticReport {
            related_documents: None,
            full_document_diagnostic_report: FullDocumentDiagnosticReport {
                result_id: Some(report.result_id),
                items: report.items,
            },
        },
    )
}

/// The single diagnostic provider accepts an omitted identifier for legacy
/// clients and its own announced identifier. A different provider is not
/// ours to report.
fn check_identifier(identifier: Option<&str>) -> Result<(), ResponseError> {
    if identifier.is_some_and(|identifier| identifier != DIAGNOSTIC_IDENTIFIER) {
        return Err(ResponseError::new(
            async_lsp::ErrorCode::INVALID_PARAMS,
            "unknown diagnostic provider identifier",
        ));
    }
    Ok(())
}

pub(super) fn register(router: &mut Router<ServerState>) {
    router
        .request::<DocumentDiagnosticRequest, _>(|state, params| {
            let uri = params.text_document.uri;
            let previous = params.previous_result_id;
            let client = state.client.clone();
            let document = uri.clone();
            let computed = check_identifier(params.identifier.as_deref()).map(|()| {
                on_snapshot_prepared::<DocumentDiagnosticRequest, _, _, _>(
                    state,
                    None,
                    move |state| document_pull(state, &document),
                )
            });
            async move {
                let report = computed?.await?;
                if let Some(report) = &report
                    && previous.as_deref() != Some(report.result_id.as_str())
                {
                    log_internal_errors(&client, &uri, report);
                }
                Ok(into_document_report(report, previous.as_deref()))
            }
        })
        .request::<WorkspaceDiagnosticRequest, _>(|state, params| {
            let computed = check_identifier(params.identifier.as_deref())
                .map(|()| workspace::workspace_pull(state, params));
            async move { computed?.await }
        });
}
