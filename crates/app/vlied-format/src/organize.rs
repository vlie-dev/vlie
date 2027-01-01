// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie fmt --organize-imports` (`SPC-0750`, `REQ-9931`): the organize-imports
//! edit of each selected file, which formatting then lays out.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_core::{ContentHash, FileId, Language};
use vlie_diagnostics::Severity;
use vlie_formatter::FormatOptions;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};

/// Loads the classpath and sets the analysis configuration that organizing
/// needs, which a plain formatting run doesn't, and returns the classpath's
/// warnings.
///
/// The project's `[lint]` table decides what `vlie check` reports, not what
/// organizing removes, so the analysis runs with the defaults and reports
/// every severity, the unused imports among them.
pub(super) fn prepare(db: &mut VlieDatabase, roots: &[PathBuf]) -> Vec<String> {
    let warnings = vlie_workspace::bootstrap_classpath_roots(db, roots)
        .iter()
        .map(ToString::to_string)
        .collect();
    let config = vlie_workspace::diagnostics_config(
        db,
        &vlie_sync_dispatch::Config::default(),
        std::path::Path::new("."),
        Some(Severity::Hint),
        None,
    );
    db.set_diagnostics_config(config);
    warnings
}

#[cfg(feature = "test-utils")]
thread_local! {
    static TWIN_CONTENT_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Read and reset the thread-local count of actual text comparisons.
#[cfg(feature = "test-utils")]
pub fn take_twin_content_checks() -> usize {
    TWIN_CONTENT_CHECKS.with(|checks| checks.replace(0))
}

/// The first lookup of an omitted source indexes the live files by language
/// and content hash. Each hit still verifies the actual text.
pub type ContentIndex = FxHashMap<(Language, ContentHash), Vec<FileId>>;

/// The database file that analyzes the target at `path`, whose text is `text`.
///
/// The workspace scan leaves out a file that decodes like an earlier one
/// (`REQ-7029`) and the files of directories it prunes. A copy is analyzed as
/// its twin, which holds the same text, so the two organize alike and a
/// second run changes nothing. Any other file left out joins the database
/// alone, with no module, so it resolves what its own text and the classpath
/// declare.
pub fn analyzed_file(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    twins: &mut Option<ContentIndex>,
    path: &Path,
    language: Language,
    text: &str,
) -> SourceFile {
    let same = |file: &SourceFile| {
        #[cfg(feature = "test-utils")]
        TWIN_CONTENT_CHECKS.with(|checks| checks.set(checks.get() + 1));
        file.language(db) == language && file.content(db).as_ref() == text
    };
    let indexed = vfs.lookup(&Vfs::canonical_path(path));
    if let Some(file) = indexed.and_then(|id| db.lookup_file(id)).filter(same) {
        return file;
    }
    let hash = ContentHash::of(text);
    let twins = twins.get_or_insert_with(|| {
        let mut index = ContentIndex::default();
        for id in vfs.all_files() {
            if let Some(file) = db.lookup_file(id) {
                index
                    .entry((file.language(db), file.content_hash(db)))
                    .or_default()
                    .push(id);
            }
        }
        index
    });
    let matching = twins.entry((language, hash)).or_default();
    if let Some(twin) = matching
        .iter()
        .filter_map(|&id| db.lookup_file(id))
        .find(same)
    {
        return twin;
    }
    let id = vfs.intern_file(path, FileLanguage::from_path(path));
    let file = SourceFile::new(
        &*db,
        id,
        vlie_salsa::SourceText::from(text),
        hash,
        language,
        Default::default(),
    );
    db.insert_file(id, file);
    matching.push(id);
    file
}

/// A parse finding or incomplete import analysis requires skipping the file.
#[derive(Debug)]
pub(super) struct IncompleteAnalysis;

/// `file`'s text with its import block organized under `options`, or `None`
/// when the block is organized already or the file isn't organized.
///
/// A file that doesn't parse, through the lexer or the whole parse, is left as
/// it is. A file with an unresolved name keeps its unused imports, whether or
/// not `vlie check` would report the name, and has its imports ordered. A
/// capped or partial report leaves the file as it is. A panic while
/// analyzing the file returns `IncompleteAnalysis` after logging the
/// failure. Cancellation propagates.
pub(super) fn organized_text_with(
    db: &VlieDatabase,
    file: SourceFile,
    options: &FormatOptions,
    analyze: impl FnOnce() -> vlie_analysis::DiagnosticReport,
) -> Result<Option<String>, IncompleteAnalysis> {
    let work = std::panic::AssertUnwindSafe(|| {
        let parses = vlie_parse_queries::queries::lexer_diagnostics(db, file).is_empty()
            && vlie_parse_queries::queries::full_parser_diagnostics(db, file).is_empty();
        if !parses {
            return Err(IncompleteAnalysis);
        }
        let report = analyze();
        if report.partial || report.capped {
            return Err(IncompleteAnalysis);
        }
        let mut shown = report.diagnostics.to_vec();
        shown.extend(vlie_analysis::unresolved_name_diagnostics(db, file));
        Ok(vlie_ide_code_actions::code_actions::organized_text(
            db, file, &shown, options,
        ))
    });
    match vlie_runtime::isolation::catch(work) {
        Ok(text) => text,
        Err(payload) => {
            if payload.is::<vlie_salsa::Cancelled>() {
                std::panic::resume_unwind(payload);
            }
            tracing::warn!(target: "vlied_engine::fmt::organize", "analysis panicked while organizing imports; the file is left as it is");
            Err(IncompleteAnalysis)
        }
    }
}
