// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `semantic` layer dump: what `vlie-analysis` computes for a file over
//! its resolved bodies, before the diagnostics are composed.
//!
//! - `## Semantic`: the semantic stage's diagnostics of the primary file.
//! - `## References`: each use the file's reference index holds, in source
//!   order, with the declaration it names (REQ-9204).
//! - `## Class file notes`: what the class file of each class the file
//!   declares holds of its annotations, for a file that has any.

use std::fmt::Write as _;

use rowan::TextRange;
use vlie_analysis::navigation::{def_location, def_name};
use vlie_analysis::references::{ReferenceKind, file_references};
use vlie_gold::GoldWriter;
use vlie_gold::diag::FileText;
use vlie_salsa::SourceFile;

pub fn render(writer: &GoldWriter) -> String {
    let db = writer.test_db().db();
    let mut out = writer.format_diagnostics(
        "Semantic",
        &vlie_analysis::semantic_diagnostics(db, writer.primary_file()),
    );
    for index in 0..writer.files().len() {
        let file = writer.source_file(index);
        let label = match writer.label(index) {
            Some(label) => format!(" [{label}]"),
            None => String::new(),
        };
        section(&mut out, "References", &label, &references(writer, index));
        let notes = class_file_notes(writer, file);
        if !notes.is_empty() {
            section(&mut out, "Class file notes", &label, &notes);
        }
    }
    out
}

fn section(out: &mut String, heading: &str, label: &str, body: &str) {
    let _ = write!(out, "\n## {heading}{label}\n{body}");
}

/// The uses the embedded file at `index` holds, one a line: where the use
/// starts, its kind, its text and the declaration it names. The declarations
/// themselves are left out.
fn references(writer: &GoldWriter, index: usize) -> String {
    let db = writer.test_db().db();
    let file = writer.source_file(index);
    let view = vlie_def::ClassViewKey::of_file(db, file.file_id(db));
    let content = &writer.files()[index].content;
    let text = FileText {
        content,
        first_line: 0,
    };
    let index = file_references(db, file);
    let mut rows: Vec<(u32, u32, String)> = Vec::new();
    let mut row = |range: TextRange, kind: &str, symbol: &str| {
        let start = u32::from(range.start());
        let at = text.line_col(start as usize);
        rows.push((
            start,
            u32::from(range.end()),
            format!("{at} {kind} `{}` -> {symbol}\n", &content[range]),
        ));
    };
    for symbol in index.symbols() {
        let name = def_name(db, view, symbol).unwrap_or_else(|| "<unnamed>".into());
        let declared = def_location(db, symbol)
            .and_then(|location| db.lookup_file(location.file))
            .map(|declaring| format!(" in {}", declaring.path(db)))
            .unwrap_or_default();
        let symbol_text = format!("{name}{declared}");
        for &(range, kind) in index.of(symbol) {
            let kind = match kind {
                ReferenceKind::Declaration => continue,
                ReferenceKind::Read => "read",
                ReferenceKind::Write => "write",
                ReferenceKind::TypeRef => "type",
                ReferenceKind::Import => "import",
                ReferenceKind::Operator => "operator",
            };
            row(range, kind, &symbol_text);
        }
        for &range in index.documentation_of(symbol) {
            row(range, "documentation", &symbol_text);
        }
    }
    rows.sort();
    rows.into_iter().map(|(.., line)| line).collect()
}

/// The enum constants the annotations of each class of `file` name, by the
/// class's path: `Annotation: Enum.CONSTANT`, or `default` for the default of
/// the class's own element. A class with none has no line.
fn class_file_notes(writer: &GoldWriter, file: SourceFile) -> String {
    let db = writer.test_db().db();
    let mut classes: Vec<String> = vlie_analysis::class_files::source_class_notes(db, file)
        .iter()
        .filter(|(_, notes)| !notes.annotation_enum_constants.is_empty())
        .map(|(path, notes)| {
            let mut class = format!("{}\n", path.join("."));
            for noted in &notes.annotation_enum_constants {
                let owner = noted.annotation.as_deref().unwrap_or("default");
                let _ = writeln!(class, "  {owner}: {}.{}", noted.enum_class, noted.constant);
            }
            class
        })
        .collect();
    classes.sort();
    classes.concat()
}
