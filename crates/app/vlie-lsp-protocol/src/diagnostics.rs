// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One file's diagnostics in protocol form, shared by pull and push
//! (ADR-0443).
//!
//! Both modes use [`file_diagnostics_from_reports`], so a pulled report and a
//! pushed one for the same revision never disagree. The report's `resultId`
//! is a hash of its items, so an unchanged report is recognized whatever
//! revision produced it (REQ-9855).

mod message;

use message::{escape_markdown, markdown_message};

use gen_lsp_types::{
    Code, CodeDescription, Diagnostic as LspDiagnostic, DiagnosticRelatedInformation,
    DiagnosticSeverity, DiagnosticTag as LspDiagnosticTag, MarkupContent, MarkupKind, Message,
};
use salsa::Database;
use vlie_analysis::UnitReport;
use vlie_diagnostics::{Diagnostic, DiagnosticTag, Severity};
use vlie_parse_queries::LineIndex;
use vlie_salsa::{SourceFile, VlieDatabase};

use crate::convert::Converter;
use crate::position::{Encoding, PositionCodec};
use crate::uri_mapper::UriMapper;

/// How the client wants diagnostics rendered.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendering {
    /// The position encoding negotiated at `initialize`.
    pub encoding: Encoding,
    /// Whether the client takes a message as Markdown (REQ-9877).
    pub markup: bool,
}

/// One file's diagnostics and the id that names them.
#[derive(Clone, Debug, PartialEq)]
pub struct FileReport {
    /// The diagnostics, in the order the analysis gives them: by range,
    /// then code (REQ-9893).
    pub items: Vec<LspDiagnostic>,
    /// Each item as the analysis reported it, in the same order, which a
    /// code action reads what it fixes from (ADR-0459).
    pub sources: Vec<Diagnostic>,
    /// Whether analysis was interrupted in any compilation view of this file.
    pub partial: bool,
    /// A hash of `items`, stable across revisions that produce them.
    pub result_id: String,
}

impl FileReport {
    /// Add `items`, whose diagnostics are `sources`, after the report's own.
    pub fn append(&mut self, items: Vec<LspDiagnostic>, sources: Vec<Diagnostic>) {
        if items.is_empty() {
            return;
        }
        self.items.extend(items);
        self.sources.extend(sources);
        self.result_id = result_id(&self.items);
    }

    /// The report of a file the server has no diagnostics for.
    pub fn empty() -> Self {
        FileReport {
            items: Vec::new(),
            sources: Vec::new(),
            partial: false,
            result_id: result_id(&[]),
        }
    }
}

/// What a request needs to compute a document's report as delivery sends
/// it: the document's views and rendering, read on
/// the main loop (ADR-0459).
#[derive(Clone)]
pub struct Shown {
    views: Vec<vlie_core::FileId>,
    rendering: Rendering,
    uris: UriMapper,
}

impl Shown {
    /// Builds a [`Shown`] snapshot from precomputed views, rendering, and URI mapper.
    pub fn new(views: Vec<vlie_core::FileId>, rendering: Rendering, uris: UriMapper) -> Self {
        Shown {
            views,
            rendering,
            uris,
        }
    }

    /// The report the client was sent for the document on `db`.
    pub fn report(&self, db: &VlieDatabase) -> FileReport {
        let sources: Vec<SourceFile> = self
            .views
            .iter()
            .filter_map(|&id| db.lookup_file(id))
            .collect();
        file_diagnostics(db, &sources, self.rendering, &self.uris)
    }
}

/// The diagnostics of `file` on `db`, with each code's configured severity
/// and the disabled ones dropped, as `vlie check` reports them.
pub fn file_diagnostics(
    db: &VlieDatabase,
    views: &[SourceFile],
    rendering: Rendering,
    uris: &UriMapper,
) -> FileReport {
    let reports = vlie_analysis::diagnostics_for_streaming_at(
        db,
        views,
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
        db.availability(),
        |_, _| {},
    )
    .unwrap_or_else(|_| resume_cancellation(db));
    file_diagnostics_from_reports(db, &reports, rendering, uris)
}

/// Re-enter the executor's cancellation boundary, preserving a pending write
/// when the snapshot has one and signaling local cancellation otherwise.
fn resume_cancellation(db: &VlieDatabase) -> ! {
    db.unwind_if_revision_cancelled();
    std::panic::resume_unwind(Box::new(salsa::Cancelled::Local))
}

/// Merge a physical file's precomputed views and render one protocol report.
/// Views come in VFS order with the physical source first.
pub fn file_diagnostics_from_reports(
    db: &VlieDatabase,
    views: &[UnitReport],
    rendering: Rendering,
    uris: &UriMapper,
) -> FileReport {
    let Some(first) = views.first() else {
        return FileReport::empty();
    };
    let partial = views.iter().any(|report| report.partial);
    let text = first.unit.content(db);
    let lines = LineIndex::new(text);
    let codec = PositionCodec::new(rendering.encoding, text, &lines);
    let ids: Vec<_> = views.iter().map(|view| view.unit.file_id(db)).collect();
    let file_path = vlie_core::path_from_logical(first.unit.path(db).as_str());
    let baseline = vlie_salsa::diagnostics_config_for_file(db, ids[0])
        .and_then(|file| file.config().baseline(db));
    let reports = views.iter().flat_map(|view| {
        let file = view.unit.file_id(db);
        vlie_ide_diagnostic_reports::report_view(db, view, None).map(move |item| (file, item))
    });
    let mut merged = vlie_ide_diagnostic_reports::merge_reported_views(
        db,
        reports,
        |_| ids[0],
        |_| ids.clone(),
        |(diagnostic, severity)| vlie_ide_diagnostic_reports::FindingMetadata {
            diagnostic,
            severity: *severity,
            partial,
        },
    );
    if let Some(mut remaining) = baseline.and_then(|b| b.file_matcher(&file_path)) {
        let messages: Vec<String> = merged
            .iter()
            .map(|entry| {
                vlie_ide_diagnostic_reports::labelled_message(
                    &entry.finding.0,
                    &entry.compilations,
                    partial,
                )
            })
            .collect();
        let mut order: Vec<usize> = (0..merged.len()).collect();
        order.sort_by(|&a, &b| {
            let (da, db_diag) = (&merged[a].finding.0, &merged[b].finding.0);
            da.range
                .start()
                .cmp(&db_diag.range.start())
                .then_with(|| da.code().cmp(db_diag.code()))
                .then_with(|| da.range.end().cmp(&db_diag.range.end()))
                .then_with(|| messages[a].cmp(&messages[b]))
        });
        let mut keep = vec![true; merged.len()];
        for index in order {
            let diagnostic = &merged[index].finding.0;
            if remaining.suppress(diagnostic.code(), &messages[index]) {
                keep[index] = false;
            }
        }
        let mut keep = keep.into_iter();
        merged.retain(|_| keep.next() == Some(true));
    }
    let mut locations = Converter::new(db, uris, rendering.encoding);
    let (items, sources): (Vec<LspDiagnostic>, Vec<Diagnostic>) = merged
        .into_iter()
        .map(|merged| {
            let (diagnostic, severity) = merged.finding;
            let mut compilations = merged.compilations;
            let mut item = convert(&diagnostic, severity, &codec, rendering.markup);
            item.related_information = related_information(&mut locations, &diagnostic);
            let message = match &mut item.message {
                Message::String(text) => text,
                Message::MarkupContent(markup) => &mut markup.value,
            };
            if rendering.markup {
                for name in &mut compilations {
                    *name = escape_markdown(name);
                }
            }
            if !compilations.is_empty() {
                use std::fmt::Write as _;
                let _ = write!(message, " [only in {}]", compilations.join(", "));
            }
            if partial {
                message.push_str(" [partial analysis]");
                item.data = Some(serde_json::json!({ "partial": true }));
            }
            (item, diagnostic)
        })
        .unzip();
    let result_id = result_id(&items);
    FileReport {
        items,
        sources,
        partial,
        result_id,
    }
}

/// `diagnostic` in protocol form at `severity`, with its code's tag and
/// documentation link. The capability filter drops what the client doesn't
/// declare, so every field goes out (SPC-0262).
pub fn convert(
    diagnostic: &Diagnostic,
    severity: Severity,
    codec: &PositionCodec<'_>,
    markup: bool,
) -> LspDiagnostic {
    let range = codec.range(
        u32::from(diagnostic.range.start()),
        u32::from(diagnostic.range.end()),
    );
    let message = if markup {
        Message::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: markdown_message(diagnostic),
        })
    } else {
        Message::String(diagnostic.message().into_owned())
    };
    let code = diagnostic.code();
    LspDiagnostic {
        range,
        severity: Some(match severity {
            Severity::Error => DiagnosticSeverity::Error,
            Severity::Warning => DiagnosticSeverity::Warning,
            Severity::Information => DiagnosticSeverity::Information,
            Severity::Hint => DiagnosticSeverity::Hint,
        }),
        code: Some(Code::String(code.to_owned())),
        code_description: Some(CodeDescription {
            href: crate::uri::diagnostic_docs(code),
        }),
        source: Some("vlie".to_owned()),
        message,
        tags: diagnostic.kind.tag().map(|tag| {
            vec![match tag {
                DiagnosticTag::Unnecessary => LspDiagnosticTag::Unnecessary,
                DiagnosticTag::Deprecated => LspDiagnosticTag::Deprecated,
            }]
        }),
        related_information: None,
        data: None,
    }
}

/// `diagnostic`'s related locations in protocol form, each in the file the
/// database holds it in, or `None` when it has none. A location whose file
/// the database no longer holds is dropped.
fn related_information(
    converter: &mut Converter<'_>,
    diagnostic: &Diagnostic,
) -> Option<Vec<DiagnosticRelatedInformation>> {
    let related: Vec<DiagnosticRelatedInformation> = diagnostic
        .related()
        .iter()
        .filter_map(|location| {
            let target = converter.range(location.file, location.range).ok()?;
            Some(DiagnosticRelatedInformation {
                location: target,
                message: location.message.to_string(),
            })
        })
        .collect();
    (!related.is_empty()).then_some(related)
}

/// A stable id for `items`: the xxHash3 of their JSON, in hex.
pub fn result_id(items: &[LspDiagnostic]) -> String {
    let bytes = serde_json::to_vec(items).unwrap_or_default();
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&bytes))
}
