// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie fmt --organize-imports` (`SPC-0750`, `REQ-9931`): the organize-imports
//! edit of each selected file, which formatting then lays out.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_common::{ContentHash, Language, Severity};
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
        &vlie_project::Config::default(),
        Some(Severity::Hint),
    );
    db.set_diagnostics_config(config);
    warnings
}

/// The database file that analyzes the target at `path`, whose text is `text`.
///
/// The workspace scan leaves out a file that decodes like an earlier one
/// (`REQ-7029`) and the files of directories it prunes. A copy is analyzed as
/// its twin, which holds the same text, so the two organize alike and a
/// second run changes nothing. Any other file left out joins the database
/// alone, with no module, so it resolves what its own text and the classpath
/// declare.
pub(super) fn analyzed_file(
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    path: &Path,
    language: Language,
    text: &str,
) -> SourceFile {
    let same =
        |file: &SourceFile| file.language(db) == language && file.content(db).as_ref() == text;
    let indexed = vfs.lookup(&Vfs::canonical_path(path));
    if let Some(file) = indexed.and_then(|id| db.lookup_file(id)).filter(same) {
        return file;
    }
    if let Some(twin) = vfs
        .all_files()
        .filter_map(|id| db.lookup_file(id))
        .find(same)
    {
        return twin;
    }
    let id = vfs.intern_file(path, FileLanguage::from_path(path));
    let file = SourceFile::new(
        &*db,
        id,
        Arc::from(text),
        ContentHash::of(text),
        language,
        Default::default(),
    );
    db.insert_file(id, file);
    file
}

/// `file`'s text with its import block organized under `options`, or `None`
/// when the block is organized already or the file isn't organized.
///
/// A file that doesn't parse, through the lexer or the whole parse, is left as
/// it is. A file with an unresolved name keeps its unused imports, whether or
/// not `vlie check` would report the name, and has its imports ordered. A
/// panic while analyzing the file leaves it as it is and is logged; a
/// cancellation propagates.
pub(super) fn organized_text(
    db: &VlieDatabase,
    file: SourceFile,
    options: &FormatOptions,
) -> Option<String> {
    let work = std::panic::AssertUnwindSafe(|| {
        let parses = vlie_parser::queries::lexer_diagnostics(db, file).is_empty()
            && vlie_parser::queries::full_parser_diagnostics(db, file).is_empty();
        if !parses {
            return None;
        }
        let mut shown = vlie_analysis::all_diagnostics(db, file).to_vec();
        shown.extend(vlie_analysis::unresolved_name_diagnostics(db, file));
        vlie_service::fixes::organized_text(db, file, &shown, options)
    });
    match vlie_common::isolation::catch(work) {
        Ok(text) => text,
        Err(payload) => {
            if payload.is::<vlie_salsa::Cancelled>() {
                std::panic::resume_unwind(payload);
            }
            tracing::warn!("analysis panicked while organizing imports; the file is left as it is");
            None
        }
    }
}
