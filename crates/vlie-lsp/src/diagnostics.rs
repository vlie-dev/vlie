// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One file's diagnostics in protocol form, shared by pull and push
//! (ADR-0443).
//!
//! Both modes use [`file_diagnostics_from_reports`], so a pulled report and a
//! pushed one for the same revision never disagree. The report's `resultId`
//! is a hash of its items, so an unchanged report is recognized whatever
//! revision produced it (REQ-9855).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gen_lsp_types::{
    Code, CodeDescription, Diagnostic as LspDiagnostic, DiagnosticRelatedInformation,
    DiagnosticSeverity, DiagnosticTag as LspDiagnosticTag, MarkupContent, MarkupKind, Message,
};
use salsa::Database;
use vlie_analysis::UnitReport;
use vlie_common::{Diagnostic, DiagnosticKind, DiagnosticTag, Severity};
use vlie_parser::LineIndex;
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};

use crate::convert::Converter;
use crate::position::{Encoding, PositionCodec};
use crate::server::{ModuleWorkingSets, UriMapper};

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
    fn append(&mut self, items: Vec<LspDiagnostic>, sources: Vec<Diagnostic>) {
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
pub(crate) struct Shown {
    views: Vec<vlie_common::FileId>,
    rendering: Rendering,
    uris: UriMapper,
}

impl Shown {
    /// The shown diagnostics of the document `uri` names.
    pub(crate) fn of(state: &crate::server::ServerState, uri: &gen_lsp_types::Uri) -> Self {
        let views = match crate::document::locate(state, uri) {
            crate::document::Located::File(file) => crate::delivery::delivered_views(state, file),
            _ => Vec::new(),
        };
        Shown {
            views,
            rendering: state.delivery.rendering,
            uris: state.uri_mapper(),
        }
    }

    /// The report the client was sent for the document on `db`.
    pub(crate) fn report(&self, db: &VlieDatabase) -> FileReport {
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
pub(crate) fn resume_cancellation(db: &VlieDatabase) -> ! {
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
    let file_path = vlie_common::path_from_logical(first.unit.path(db).as_str());
    let baseline = vlie_salsa::diagnostics_config_for_file(db, ids[0])
        .and_then(|file| file.config().baseline(db));
    let reports = views.iter().flat_map(|view| {
        let file = view.unit.file_id(db);
        vlie_service::diagnostics::report_view(db, view, None).map(move |item| (file, item))
    });
    let mut merged = vlie_service::diagnostics::merge_reported_views(
        db,
        reports,
        |_| ids[0],
        |_| ids.clone(),
        |(diagnostic, severity)| vlie_service::diagnostics::FindingMetadata {
            diagnostic,
            severity: *severity,
            partial,
        },
    );
    if let Some(mut remaining) = baseline.and_then(|b| b.file_matcher(&file_path)) {
        let messages: Vec<String> = merged
            .iter()
            .map(|entry| {
                vlie_service::diagnostics::labelled_message(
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
            let compilations = merged.compilations;
            let mut item = convert(&diagnostic, severity, &codec, rendering.markup);
            item.related_information = related_information(&mut locations, &diagnostic);
            let message = match &mut item.message {
                Message::String(text) => text,
                Message::MarkupContent(markup) => &mut markup.value,
            };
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

/// The diagnostics of each build module's compilation as a whole, by the
/// build descriptor that shows them, each at the descriptor's start
/// (ADR-0545, REQ-9997). A module with no descriptor, the default
/// compilation's, has no file to show them on. `-Werror`'s diagnostic isn't
/// among them, because the server analyzes open files only and can't tell
/// whether a compilation has a warning.
pub fn compilation_reports(
    db: &VlieDatabase,
    rendering: Rendering,
) -> Vec<(std::path::PathBuf, FileReport)> {
    compilation_reports_in(db, rendering, &ModuleWorkingSets::default())
}

/// Like [`compilation_reports`], scoped to the modules admitted by
/// `working_sets` (`REQ-9907`).
pub(crate) fn compilation_reports_in(
    db: &VlieDatabase,
    rendering: Rendering,
    working_sets: &ModuleWorkingSets,
) -> Vec<(std::path::PathBuf, FileReport)> {
    if db.availability() < AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let Some(options) = db.compiler_options() else {
        return Vec::new();
    };
    let descriptors = options.descriptors(db);
    let mut by_descriptor: BTreeMap<_, Vec<_>> = descriptors
        .iter()
        .filter(|(module, path)| {
            let model_id = options.model_module_id(db, module.as_str());
            working_sets.contains_module(Some(model_id), Some(path.as_path()))
        })
        .map(|(_, path)| (path.clone(), Vec::new()))
        .collect();
    for found in
        vlie_service::diagnostics::report_compilations(db, [], None, None, |module, descriptor| {
            working_sets.contains_module(module, descriptor)
        })
    {
        if let Some(path) = found.descriptor {
            by_descriptor
                .entry(path)
                .or_default()
                .push((found.diagnostic, found.severity));
        }
    }
    let lines = LineIndex::new("");
    let codec = PositionCodec::new(rendering.encoding, "", &lines);
    by_descriptor
        .into_iter()
        .map(|(path, mut diagnostics)| {
            if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, &path)
                .and_then(|config| config.baseline(db))
                .and_then(|baseline| baseline.file_matcher(&path))
            {
                let mut order: Vec<usize> = (0..diagnostics.len()).collect();
                order.sort_by(|&a, &b| {
                    let (da, db_diag) = (&diagnostics[a].0, &diagnostics[b].0);
                    da.code()
                        .cmp(db_diag.code())
                        .then_with(|| da.message().cmp(&db_diag.message()))
                });
                let mut keep = vec![true; diagnostics.len()];
                for index in order {
                    let diagnostic = &diagnostics[index].0;
                    if remaining.suppress(diagnostic.code(), &diagnostic.message()) {
                        keep[index] = false;
                    }
                }
                let mut keep = keep.into_iter();
                diagnostics.retain(|_| keep.next() == Some(true));
            }
            let (items, sources): (Vec<LspDiagnostic>, Vec<Diagnostic>) = diagnostics
                .into_iter()
                .map(|(diagnostic, severity)| {
                    (
                        convert(&diagnostic, severity, &codec, rendering.markup),
                        diagnostic,
                    )
                })
                .unzip();
            let result_id = result_id(&items);
            let report = FileReport {
                items,
                sources,
                partial: false,
                result_id,
            };
            (path, report)
        })
        .collect()
}

/// What goes on a build file rather than in source: each build module's
/// compilation diagnostics, and the notice that a folder's model is stale
/// (REQ-1132) on each file of `stale`.
#[must_use]
pub fn descriptor_reports(
    db: &VlieDatabase,
    rendering: Rendering,
    stale: &BTreeSet<PathBuf>,
) -> Descriptors {
    descriptor_reports_in(db, rendering, stale, &ModuleWorkingSets::default())
}

/// Like [`descriptor_reports`], scoped to the modules admitted by
/// `working_sets` (`REQ-9907`).
#[must_use]
pub(crate) fn descriptor_reports_in(
    db: &VlieDatabase,
    rendering: Rendering,
    stale: &BTreeSet<PathBuf>,
    working_sets: &ModuleWorkingSets,
) -> Descriptors {
    let mut reports = Descriptors::default();
    for (path, report) in compilation_reports_in(db, rendering, working_sets) {
        reports.insert(path, report);
    }
    let lines = LineIndex::new("");
    let codec = PositionCodec::new(rendering.encoding, "", &lines);
    let diagnostic = Diagnostic::of_compilation(DiagnosticKind::ProjectModelStale, []);
    for path in stale {
        if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, path)
            .and_then(|config| config.baseline(db))
            .and_then(|baseline| baseline.file_matcher(path))
            && remaining.suppress(diagnostic.code(), &diagnostic.message())
        {
            continue;
        }
        let report = reports.entry(path.clone());
        let severity = diagnostic.kind.default_severity();
        let item = convert(&diagnostic, severity, &codec, rendering.markup);
        report.append(vec![item], vec![diagnostic.clone()]);
    }
    reports
}

/// The reports of [`descriptor_reports`], by build file.
#[derive(Default)]
pub struct Descriptors(BTreeMap<PathBuf, (PathBuf, FileReport)>);

impl Descriptors {
    fn insert(&mut self, path: PathBuf, report: FileReport) {
        let canonical = vlie_vfs::Vfs::canonical_path(&path);
        match self.0.entry(canonical) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((path, report));
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().1.append(report.items, report.sources);
            }
        }
    }

    /// Keep a canonical identity for lookup and the descriptor's own
    /// spelling for delivery. Aliases share one report.
    fn entry(&mut self, path: PathBuf) -> &mut FileReport {
        let canonical = vlie_vfs::Vfs::canonical_path(&path);
        &mut self
            .0
            .entry(canonical)
            .or_insert_with(|| (path, FileReport::empty()))
            .1
    }

    /// Take the report of the file at `path`, however the path spells it.
    pub fn take(&mut self, path: &Path) -> Option<FileReport> {
        if self.0.is_empty() {
            return None;
        }
        let key = vlie_vfs::Vfs::canonical_path(path);
        self.0.remove(&key).map(|(_, report)| report)
    }

    /// Merge a workspace source by its already canonical database path.
    /// Avoid looking up filesystem metadata for every source in a pull.
    pub(crate) fn merge_into_file(
        &mut self,
        db: &VlieDatabase,
        file: vlie_common::FileId,
        uri: &gen_lsp_types::Uri,
        report: &mut FileReport,
    ) {
        if self.0.is_empty() {
            return;
        }
        if let Some(source) = db.lookup_file(file) {
            let key = vlie_common::path_from_logical(source.path(db).as_str());
            if let Some((_, found)) = self.0.remove(&key) {
                report.append(found.items, found.sources);
            }
        } else if let Some(path) = crate::uri::to_path(uri) {
            self.merge_into(&path, report);
        }
    }

    /// Add to `report`, the diagnostics of the source file at `path`, what
    /// goes on it as a build file, because a client holds one list per file.
    pub fn merge_into(&mut self, path: &Path, report: &mut FileReport) {
        if let Some(found) = self.take(path) {
            report.append(found.items, found.sources);
        }
    }

    /// The reports left, by build file.
    pub fn into_reports(self) -> impl Iterator<Item = (PathBuf, FileReport)> {
        let mut reports: Vec<_> = self.0.into_values().collect();
        reports.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        reports.into_iter()
    }
}

/// `diagnostic` in protocol form at `severity`, with its code's tag and
/// documentation link. The capability filter drops what the client doesn't
/// declare, so every field goes out (SPC-0262).
fn convert(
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

/// The message with each argument, the code it quotes, as a Markdown code
/// span, and the template's own text escaped (REQ-9877).
///
/// A template that wraps a placeholder in quotes, `'{0}'`, loses the quotes,
/// because the code span already marks the code.
pub fn markdown_message(diagnostic: &Diagnostic) -> String {
    let template = diagnostic.kind.message();
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let Ok(index) = after[..close].parse::<usize>() else {
            out.push_str(&escape_markdown(&rest[..=open]));
            rest = after;
            continue;
        };
        let mut before = &rest[..open];
        let mut tail = &after[close + 1..];
        if before.ends_with('\'') && tail.starts_with('\'') {
            before = &before[..before.len() - 1];
            tail = &tail[1..];
        }
        out.push_str(&escape_markdown(before));
        match diagnostic.args.get(index) {
            Some(arg) => out.push_str(&code_span(arg)),
            None => out.push_str(&escape_markdown(&rest[open..open + close + 2])),
        }
        rest = tail;
    }
    out.push_str(&escape_markdown(rest));
    out
}

/// `text` as a Markdown code span, with a fence longer than any backtick run
/// inside it.
fn code_span(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A stable id for `items`: the xxHash3 of their JSON, in hex.
pub fn result_id(items: &[LspDiagnostic]) -> String {
    let bytes = serde_json::to_vec(items).unwrap_or_default();
    format!("{:016x}", xxhash_rust::xxh3::xxh3_64(&bytes))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use vlie_common::DiagnosticKind;
    use vlie_salsa::DiagnosticsConfig;

    #[cfg(unix)]
    #[test]
    fn descriptor_aliases_share_one_report() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("build.gradle.kts");
        let alias = directory.path().join("alias.kts");
        std::fs::write(&path, "plugins {}").unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let mut descriptors = Descriptors::default();
        let mut report = FileReport::empty();
        report.items.push(LspDiagnostic::default());
        descriptors.insert(path.clone(), report);
        assert_eq!(descriptors.take(&alias).unwrap().items.len(), 1);
        assert!(descriptors.take(&path).is_none());
    }

    #[test]
    fn precomputed_findings_respect_the_configured_severity_floor() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_salsa::TestDb;

        let mut db = TestDb::new();
        let (unit, _) = db.add_java("class A {}");
        let config = DiagnosticsConfig::new(
            db.db(),
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            Some(Severity::Error),
        );
        db.db_mut().set_diagnostics_config(config);
        let range = rowan::TextRange::up_to(1.into());
        let report = file_diagnostics_from_reports(
            db.db(),
            &[UnitReport {
                unit,
                diagnostics: Arc::from([
                    Diagnostic::new(DiagnosticKind::UnusedImport, range),
                    Diagnostic::new(DiagnosticKind::JInternalError, range),
                ]),
                partial: false,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            }],
            Rendering::default(),
            &UriMapper::default(),
        );
        assert_eq!(report.sources.len(), 1);
        assert_eq!(report.sources[0].kind, DiagnosticKind::JInternalError);
        assert_eq!(report.items[0].severity, Some(DiagnosticSeverity::Error));
    }

    #[test]
    fn one_partial_view_marks_the_entire_file_report() {
        use vlie_common::Language;
        use vlie_salsa::TestDb;

        let mut db = TestDb::new();
        let text = "class A {}";
        let (primary, _) = db.add_file_at("A.java", text, Language::Java);
        let (secondary, _) = db.add_file_at("A.java", text, Language::Java);
        let range = rowan::TextRange::up_to(5.into());
        let views = [
            UnitReport {
                unit: primary,
                diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::JInternalError, range)]),
                partial: true,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            },
            UnitReport {
                unit: secondary,
                diagnostics: Arc::from([Diagnostic::new(DiagnosticKind::TypeMismatch, range)]),
                partial: false,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            },
        ];
        for reports in [views.clone(), [views[1].clone(), views[0].clone()]] {
            let report = file_diagnostics_from_reports(
                db.db(),
                &reports,
                Rendering::default(),
                &UriMapper::default(),
            );
            assert!(report.partial);
            assert_eq!(report.items.len(), 2);
            for item in report.items {
                assert_eq!(item.data, Some(serde_json::json!({"partial": true})));
                let Message::String(message) = item.message else {
                    panic!("expected plain diagnostics");
                };
                assert!(message.ends_with("[partial analysis]"), "{message}");
            }
            assert!(
                report
                    .sources
                    .iter()
                    .any(|d| d.kind == DiagnosticKind::TypeMismatch)
            );
        }
    }

    #[test]
    fn a_code_span_survives_backticks_inside() {
        assert_eq!(code_span("List<T>"), "`List<T>`");
        assert_eq!(code_span("a`b"), "``a`b``");
        assert_eq!(code_span("`x"), "`` `x ``");
    }

    /// REQ-9877: the quoted code becomes a code span, its quotes go, and
    /// the template's text is escaped.
    #[test]
    fn a_markdown_message_quotes_its_arguments_as_code() {
        let kind = DiagnosticKind::ALL
            .iter()
            .copied()
            .find(|k| k.message().contains("'{0}'"))
            .expect("some message quotes its first argument");
        let diagnostic = Diagnostic::with_args(
            kind,
            rowan::TextRange::new(0.into(), 1.into()),
            [smol_str::SmolStr::from("Map<K, V>")],
        );
        let rendered = markdown_message(&diagnostic);
        assert!(rendered.contains("`Map<K, V>`"), "{rendered}");
        assert!(!rendered.contains("'`"), "{rendered}");
    }

    /// A code's tag and documentation page travel with it, for the
    /// capability filter to keep where the client declares them (SPC-0262).
    #[test]
    fn a_converted_diagnostic_carries_its_tag_and_documentation() {
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::RedundantCast,
            rowan::TextRange::new(0.into(), 1.into()),
            [smol_str::SmolStr::from("int")],
        );
        let lines = LineIndex::new("x");
        let codec = PositionCodec::new(Encoding::default(), "x", &lines);
        let item = convert(&diagnostic, Severity::Warning, &codec, false);
        assert_eq!(item.tags, Some(vec![LspDiagnosticTag::Unnecessary]));
        assert_eq!(
            item.code_description.map(|d| d.href.0),
            Some("https://vlie.dev/diagnostics/J29002".to_owned())
        );
        let plain = Diagnostic::new(
            DiagnosticKind::JInternalError,
            rowan::TextRange::new(0.into(), 1.into()),
        );
        assert_eq!(convert(&plain, Severity::Error, &codec, false).tags, None);
    }

    #[test]
    fn equal_items_have_equal_result_ids() {
        assert_eq!(result_id(&[]), result_id(&[]));
    }

    /// REQ-7423: an editor reports a generated file's compilation errors as
    /// it does a written one's, and its configurable diagnostics only where
    /// `[lint].generated` is on, with no configuration or with one.
    #[test]
    fn a_generated_file_reports_errors_and_lints_only_on_request() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_common::Language;
        use vlie_salsa::TestDb;

        // The kinds a written file and a generated one report, each holding
        // a Kotlin nullable-type warning and a syntax error.
        let report = |lint_generated: Option<bool>| {
            let mut db = TestDb::new();
            let src = "package test\n\nclass A\n\nfun f(a: A??) {}\n\nfun g( {\n";
            let (written, _) = db.add_file_at("src/main/kotlin/W.kt", src, Language::Kotlin);
            let (generated, _) = db.add_file_at(
                "build/generated/source/kapt/main/G.kt",
                src,
                Language::Kotlin,
            );
            db.seal_workspace();
            if let Some(on) = lint_generated {
                let config = DiagnosticsConfig::builder(
                    BTreeSet::new(),
                    BTreeSet::new(),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    true,
                    None,
                    None,
                )
                .lint_generated(on)
                .new(db.db());
                db.db_mut().set_diagnostics_config(config);
            }
            let kinds = |file| -> Vec<DiagnosticKind> {
                file_diagnostics(
                    db.db(),
                    &[file],
                    Rendering::default(),
                    &UriMapper::default(),
                )
                .sources
                .iter()
                .map(|d| d.kind)
                .collect()
            };
            (kinds(written), kinds(generated))
        };
        let errors = |kinds: &[DiagnosticKind]| -> Vec<DiagnosticKind> {
            let mut errors: Vec<_> = kinds
                .iter()
                .copied()
                .filter(|k| k.default_severity() == vlie_common::Severity::Error)
                .collect();
            errors.sort_by_key(|k| k.code());
            errors
        };
        let lint = DiagnosticKind::KNullableTypeMultiple;

        for setting in [None, Some(false)] {
            let (written, generated) = report(setting);
            assert!(written.contains(&lint), "{setting:?}");
            assert!(!generated.contains(&lint), "{setting:?}: {generated:?}");
            assert!(!errors(&written).is_empty(), "{setting:?}");
            assert_eq!(errors(&written), errors(&generated), "{setting:?}");
        }
        let (written, generated) = report(Some(true));
        assert!(generated.contains(&lint));
        assert_eq!(written.len(), generated.len());
    }

    /// REQ-3418, REQ-3425: when one physical file participates in two
    /// compilations with different Kotlin language features, each view
    /// resolves its own feature-gated level and configurability before
    /// merging across views.
    #[test]
    fn multi_view_feature_gated_levels_resolve_per_view() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_common::{KotlinFeatures, Language, TargetVersions};
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, LanguageVersions, TestDb};

        let mut db = TestDb::new();
        let src = "fun f() {\n    var x = 1\n    (x) = 2\n}\n";
        let (plain_sf, plain_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
        let (strict_sf, strict_id) = db.add_file_at("src/Main.kt", src, Language::Kotlin);
        db.seal_workspace();

        let plain_comp = CompilationId {
            module: smol_str::SmolStr::new(":app"),
            name: smol_str::SmolStr::new("plain"),
        };
        let strict_comp = CompilationId {
            module: smol_str::SmolStr::new(":app"),
            name: smol_str::SmolStr::new("strict"),
        };
        let empty_comp = || Compilation {
            archives: None,
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Default::default()
        };
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (plain_id, plain_comp.clone()),
                (strict_id, strict_comp.clone()),
            ]),
            BTreeMap::from([(plain_comp, empty_comp()), (strict_comp, empty_comp())]),
        );
        db.db_mut().set_file_compilations(compilations);

        let strict_versions = TargetVersions {
            kotlin_features: KotlinFeatures::default()
                .with("ForbidParenthesizedLhsInAssignments", true),
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::from([(strict_id, strict_versions)]),
            TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);

        // Without disabling K01066: plain reports Warning, strict reports
        // Error; the merged diagnostic carries the most severe level (Error)
        // and no `[only in ...]` suffix because both views report it.
        let report = file_diagnostics(
            db.db(),
            &[plain_sf, strict_sf],
            Rendering::default(),
            &UriMapper::default(),
        );
        let wrapped: Vec<&LspDiagnostic> = report
            .items
            .iter()
            .zip(&report.sources)
            .filter(|(_, s)| s.kind == DiagnosticKind::KWrappedLhsInAssignment)
            .map(|(item, _)| item)
            .collect();
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0].severity, Some(DiagnosticSeverity::Error));
        if let Message::String(msg) = &wrapped[0].message {
            assert!(!msg.contains("[only in"), "unexpected label: {msg}");
        }

        // Disabling K01066 drops it in `plain` (configurable warning) while
        // keeping it at Error in `strict` (compiler error), labelled with
        // `[only in strict]`.
        let config = DiagnosticsConfig::new(
            db.db(),
            BTreeSet::from(["K01066".to_string()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
        let report = file_diagnostics(
            db.db(),
            &[plain_sf, strict_sf],
            Rendering::default(),
            &UriMapper::default(),
        );
        let wrapped: Vec<&LspDiagnostic> = report
            .items
            .iter()
            .zip(&report.sources)
            .filter(|(_, s)| s.kind == DiagnosticKind::KWrappedLhsInAssignment)
            .map(|(item, _)| item)
            .collect();
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0].severity, Some(DiagnosticSeverity::Error));
        match &wrapped[0].message {
            Message::String(msg) => assert!(msg.ends_with(" [only in strict]"), "{msg}"),
            Message::MarkupContent(m) => {
                assert!(m.value.ends_with(" [only in strict]"), "{}", m.value);
            }
        }
    }

    #[test]
    fn related_information_maps_locations_through_uri_mapper() {
        use std::sync::Arc;
        use vlie_common::Language;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let target_file = real.join("Base.java");
        let primary_file = real.join("Sub.java");
        std::fs::write(&target_file, "class Base {}\n").unwrap();
        std::fs::write(&primary_file, "class Sub {}\n").unwrap();

        #[cfg(unix)]
        let client_root = {
            let link = dir.path().join("alias");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            link
        };
        #[cfg(windows)]
        let client_root = {
            let canonical = real.canonicalize().unwrap();
            let text = canonical.to_string_lossy();
            let stripped = text.strip_prefix(r"\\?\").unwrap_or(&text);
            let mut chars = stripped.chars();
            let drive = chars.next().unwrap().to_ascii_lowercase();
            PathBuf::from(format!("{drive}{}", chars.as_str()))
        };

        let mut state = crate::server::ServerState::for_test();
        state.connection_roots = Some(vec![client_root.clone()]);
        state.roots = vec![real];
        let base_id = state
            .workspace
            .vfs
            .intern_file(&target_file, vlie_vfs::FileLanguage::Java);
        let sub_id = state
            .workspace
            .vfs
            .intern_file(&primary_file, vlie_vfs::FileLanguage::Java);
        vlie_salsa::apply_vfs_changes(
            &mut state.workspace.db,
            &[
                vlie_salsa::VfsChange::create(
                    base_id,
                    Arc::from("class Base {}\n"),
                    Language::Java,
                    vlie_common::logical_path(state.workspace.vfs.file_path(base_id)),
                    salsa::Durability::MEDIUM,
                ),
                vlie_salsa::VfsChange::create(
                    sub_id,
                    Arc::from("class Sub {}\n"),
                    Language::Java,
                    vlie_common::logical_path(state.workspace.vfs.file_path(sub_id)),
                    salsa::Durability::MEDIUM,
                ),
            ],
        );

        let sub = state.workspace.db.lookup_file(sub_id).unwrap();
        let range = rowan::TextRange::up_to(5.into());
        let diag = Diagnostic::new(DiagnosticKind::JInternalError, range).with_related(
            base_id,
            range,
            "declared here",
        );
        let report = file_diagnostics_from_reports(
            &state.workspace.db,
            &[UnitReport {
                unit: sub,
                diagnostics: Arc::from([diag]),
                partial: false,
                capped: false,
                elapsed: std::time::Duration::ZERO,
            }],
            Rendering::default(),
            &state.uri_mapper(),
        );
        let related = report.items[0]
            .related_information
            .as_ref()
            .expect("related information");
        assert_eq!(related.len(), 1);
        assert_eq!(
            related[0].location.uri,
            crate::uri::from_path(&client_root.join("Base.java"))
        );
    }
}
