// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostics an outside producer computed, reported as Vlie's own
//! (ADR-0592).
//!
//! The `ExternalDiagnostics` input holds them with their provenance. An
//! entry with a position is current while its file's text hashes to the
//! hash the producer read, and dropped otherwise, so an edit never shows a
//! position that moved; [`file_diagnostics`] reads the input and the file's
//! text, so Salsa recomputes it on either change. A producer's key reaches a
//! Vlie code only where no live check of Vlie owns that key, because a live
//! finding is current and a captured one may be stale.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_salsa::{CheckedFiles, Db, ExternalDiagnostic, Producer, SourceFile};

/// The Vlie code of a key only a running processor produces, by the key
/// and the producer's level, or `None` for a key a live check owns or no
/// descriptor names.
pub fn captured_kind(key: &str, error: bool) -> Option<DiagnosticKind> {
    let bare = key
        .strip_prefix("compiler.err.")
        .or_else(|| key.strip_prefix("compiler.warn."))?;
    Some(match bare {
        "proc.messager" if error => DiagnosticKind::ProcessorError,
        "proc.messager" => DiagnosticKind::ProcessorWarning,
        "proc.file.create.last.round" => DiagnosticKind::ProcessorFileInLastRound,
        "proc.file.reopening" => DiagnosticKind::ProcessorFileReopening,
        "proc.illegal.file.name" => DiagnosticKind::ProcessorIllegalFileName,
        "proc.suspicious.class.name" => DiagnosticKind::ProcessorSuspiciousClassName,
        "proc.type.recreate" => DiagnosticKind::ProcessorTypeRecreate,
        "proc.unclosed.type.files" => DiagnosticKind::ProcessorUnclosedTypeFiles,
        "proc.duplicate.option.name" => DiagnosticKind::ProcessorDuplicateOptionName,
        "proc.duplicate.supported.annotation" => {
            DiagnosticKind::ProcessorDuplicateSupportedAnnotation
        }
        "proc.use.implicit" => DiagnosticKind::ProcessorUseImplicit,
        // Decided live where a processor's class file answers, and from the
        // capture for a processor that overrides its `getSupported*` method
        // or that javac may not initialize (ADR-0591); the compilation
        // drops a captured entry its live check decided.
        "proc.processor.incompatible.source.version" => {
            DiagnosticKind::ProcessorIncompatibleSourceVersion
        }
        "proc.redundant.types.with.wildcard" => DiagnosticKind::ProcessorRedundantTypesWithWildcard,
        "proc.malformed.supported.string" => DiagnosticKind::ProcessorMalformedSupportedString,
        "proc.unmatched.processor.options" => DiagnosticKind::ProcessorUnmatchedOptions,
        "proc.annotations.without.processors" => {
            DiagnosticKind::ProcessorAnnotationsWithoutProcessors
        }
        _ => return None,
    })
}

/// The codes a capture can carry.
pub const CAPTURED_KINDS: &[DiagnosticKind] = &[
    DiagnosticKind::ProcessorError,
    DiagnosticKind::ProcessorWarning,
    DiagnosticKind::ProcessorFileInLastRound,
    DiagnosticKind::ProcessorFileReopening,
    DiagnosticKind::ProcessorIllegalFileName,
    DiagnosticKind::ProcessorSuspiciousClassName,
    DiagnosticKind::ProcessorTypeRecreate,
    DiagnosticKind::ProcessorUnclosedTypeFiles,
    DiagnosticKind::ProcessorDuplicateOptionName,
    DiagnosticKind::ProcessorDuplicateSupportedAnnotation,
    DiagnosticKind::ProcessorUseImplicit,
    DiagnosticKind::ProcessorIncompatibleSourceVersion,
    DiagnosticKind::ProcessorRedundantTypesWithWildcard,
    DiagnosticKind::ProcessorMalformedSupportedString,
    DiagnosticKind::ProcessorUnmatchedOptions,
    DiagnosticKind::ProcessorAnnotationsWithoutProcessors,
];

/// The processor a captured entry names.
fn processor(entry: &ExternalDiagnostic) -> Option<SmolStr> {
    match &entry.producer {
        Producer::BuildJavac { processor } => processor.clone(),
        Producer::BuildKotlinc => None,
    }
}

/// The arguments of a captured code's message: javac's message, the
/// processor and the sync, or, for a code whose live check writes its own
/// sentence (ADR-0591), javac's message with the two in one sentence.
fn args(kind: DiagnosticKind, entry: &ExternalDiagnostic) -> Vec<SmolStr> {
    let processor = processor(entry).unwrap_or_default();
    match kind {
        DiagnosticKind::ProcessorIncompatibleSourceVersion
        | DiagnosticKind::ProcessorRedundantTypesWithWildcard
        | DiagnosticKind::ProcessorMalformedSupportedString
        | DiagnosticKind::ProcessorUnmatchedOptions => vec![SmolStr::from(format!(
            "{} (reported by the build's javac at sync {})",
            entry.message, entry.provenance
        ))],
        _ => vec![entry.message.clone(), processor, entry.provenance.clone()],
    }
}

/// The outside diagnostics of `file` that are current for its text.
#[salsa::tracked(returns(clone))]
pub fn file_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    if file.language(db) != Language::Java {
        return Arc::default();
    }
    let id = file.file_id(db);
    for &kind in CAPTURED_KINDS {
        if vlie_salsa::check_enabled(db, id, kind) {
            vlie_common::counters::record_check(kind);
        }
    }
    let Some(external) = db.external_diagnostics() else {
        return Arc::default();
    };
    let text = file.content(db);
    let content_hash = file.content_hash(db);
    let mut out = Vec::new();
    for entry in external.entries(db).iter() {
        let Some(position) = entry.position.as_ref().filter(|p| p.file == id) else {
            continue;
        };
        let Some(kind) = captured_kind(&entry.key, entry.error) else {
            continue;
        };
        if content_hash != position.text_hash {
            continue;
        }
        let Some(offset) = byte_offset(text, position) else {
            continue;
        };
        let Some(range) = token_at(text, offset) else {
            continue;
        };
        out.push(Diagnostic::with_args(kind, range, args(kind, entry)));
    }
    out.into()
}

/// One compilation-level outside diagnostic.
pub(crate) struct CompilationEntry {
    /// The build module whose compilation reported it.
    pub module: Option<SmolStr>,
    /// The processor it names, where the producer named one.
    pub processor: Option<SmolStr>,
    pub diagnostic: Diagnostic,
    /// The level it is reported at in the files of its module, as the build
    /// doesn't say which of the module's compilations reported it.
    pub severity: vlie_common::Severity,
}

/// The compilation-level outside diagnostics, by the build module whose
/// compilation reported them.
pub(crate) fn compilation_entries(db: &dyn Db) -> Vec<CompilationEntry> {
    let Some(external) = db.external_diagnostics() else {
        return Vec::new();
    };
    external
        .entries(db)
        .iter()
        .filter(|entry| entry.position.is_none())
        .filter_map(|entry| {
            let kind = captured_kind(&entry.key, entry.error)?;
            // The build's own javac reported it, so its options let the
            // diagnostic through; only the configuration can turn it off.
            let files = entry
                .module
                .as_ref()
                .map_or(CheckedFiles::Default, CheckedFiles::Module);
            let severity = vlie_salsa::compilation_level_by(db, files, kind, || true)?;
            Some(CompilationEntry {
                module: entry.module.clone(),
                processor: processor(entry),
                diagnostic: Diagnostic::of_compilation(kind, args(kind, entry)),
                severity,
            })
        })
        .collect()
}

/// The range a diagnostic at byte `offset` of `text` covers: the word that
/// starts there, or the one character there, or the last one at the end.
fn token_at(text: &str, offset: usize) -> Option<rowan::TextRange> {
    let rest = text.get(offset..)?;
    let word = rest
        .char_indices()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_' || *c == '$'))
        .map_or(rest.len(), |(at, _)| at);
    let (start, end) = if word > 0 {
        (offset, offset + word)
    } else if let Some(c) = rest.chars().next() {
        (offset, offset + c.len_utf8())
    } else {
        let c = text.chars().next_back()?;
        (offset - c.len_utf8(), offset)
    };
    Some(rowan::TextRange::new(
        rowan::TextSize::try_from(start).ok()?,
        rowan::TextSize::try_from(end).ok()?,
    ))
}

/// The byte offset of a producer's position in `text`: its UTF-16 index
/// where it gives one, else its one-based line and column.
fn byte_offset(text: &str, position: &vlie_salsa::ExternalPosition) -> Option<usize> {
    if let Some(units) = position.offset_utf16 {
        let mut seen = 0u32;
        for (at, c) in text.char_indices() {
            if seen >= units {
                return Some(at);
            }
            seen = seen.saturating_add(c.len_utf16() as u32);
        }
        return (seen >= units).then_some(text.len());
    }
    let line_start = if position.line <= 1 {
        0
    } else {
        text.match_indices('\n')
            .nth(position.line as usize - 2)
            .map(|(at, _)| at + 1)?
    };
    let rest = &text[line_start..];
    let line = rest.split('\n').next().unwrap_or(rest);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let column = line
        .char_indices()
        .nth(position.column.saturating_sub(1) as usize)
        .map_or(line.len(), |(at, _)| at);
    Some(line_start + column)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::ContentHash;

    #[test]
    fn a_position_is_read_by_its_utf16_index_or_its_line_and_column() {
        let text = "class A {\n\tint é = 1; int x;\n}\n";
        let at = |line, column, offset_utf16| {
            byte_offset(
                text,
                &vlie_salsa::ExternalPosition {
                    file: vlie_common::FileId::new(0),
                    line,
                    column,
                    offset_utf16,
                    text_hash: ContentHash::of(text),
                },
            )
        };
        let x = text.find("x;").unwrap();
        // `é` is one UTF-16 unit and two bytes.
        assert_eq!(at(2, 99, Some(x as u32 - 1)), Some(x));
        assert_eq!(at(2, 2, None), Some(text.find("int").unwrap()));
        assert_eq!(at(9, 1, None), None);
    }

    /// REQ-6931, REQ-6932: a captured `proc.messager` is reported as J33025
    /// at its place while the file's text is the text the build compiled,
    /// and dropped once it changes.
    #[test]
    fn a_captured_error_is_reported_until_its_file_changes() {
        let text = "package app;\n\nclass Target {}\n";
        let (mut db, file) = vlie_salsa::TestDb::single_java(text);
        db.seal_workspace();
        let entry = ExternalDiagnostic {
            producer: Producer::BuildJavac {
                processor: Some(SmolStr::new("proc.Complain")),
            },
            key: SmolStr::new("compiler.err.proc.messager"),
            error: true,
            position: Some(vlie_salsa::ExternalPosition {
                file: file.file_id(db.db()),
                line: 3,
                column: 1,
                offset_utf16: Some(text.find("class").unwrap() as u32),
                text_hash: ContentHash::of(text),
            }),
            module: None,
            message: SmolStr::new("no Target"),
            provenance: SmolStr::new("2026-12-01T00:00:00Z"),
        };
        let input =
            vlie_salsa::ExternalDiagnostics::new(db.db_mut(), vec![entry].into(), Arc::default());
        db.db_mut().set_external_diagnostics(input);

        let reported = crate::all_diagnostics(db.db(), file);
        let error = reported
            .iter()
            .find(|d| d.kind == DiagnosticKind::ProcessorError)
            .expect("no J33025");
        assert_eq!(
            usize::from(error.range.start()),
            text.find("class").unwrap()
        );
        assert_eq!(error.args[1], "proc.Complain");

        db.set_file_text(file, "package app;\n\nclass Target { }\n");
        let reported = crate::all_diagnostics(db.db(), file);
        assert!(
            !reported
                .iter()
                .any(|d| d.kind == DiagnosticKind::ProcessorError)
        );
    }

    #[test]
    fn only_a_key_a_running_processor_produces_has_a_captured_code() {
        assert_eq!(
            captured_kind("compiler.err.proc.messager", true),
            Some(DiagnosticKind::ProcessorError)
        );
        assert_eq!(
            captured_kind("compiler.warn.proc.messager", false),
            Some(DiagnosticKind::ProcessorWarning)
        );
        assert_eq!(captured_kind("compiler.err.cant.resolve", true), None);
        for &kind in CAPTURED_KINDS {
            assert!(matches!(
                kind.counterpart(),
                vlie_common::Counterpart::Javac(_)
            ));
        }
    }

    #[test]
    fn column_past_line_end_clamps_to_same_line() {
        let text = "line1\nline2\n";
        let pos = vlie_salsa::ExternalPosition {
            file: vlie_common::FileId::new(0),
            line: 1,
            column: 99,
            offset_utf16: None,
            text_hash: vlie_common::ContentHash::of(text),
        };
        assert_eq!(byte_offset(text, &pos), Some("line1".len()));
    }

    #[test]
    fn file_diagnostics_skips_kotlin_files() {
        let source = "class Target\n";
        let (mut db, file) = vlie_salsa::TestDb::single_kotlin(source);
        db.seal_workspace();
        let entry = ExternalDiagnostic {
            key: SmolStr::new("compiler.err.proc.messager"),
            error: true,
            message: SmolStr::new("bad"),
            position: Some(vlie_salsa::ExternalPosition {
                file: file.file_id(db.db()),
                line: 1,
                column: 7,
                offset_utf16: None,
                text_hash: ContentHash::of(source),
            }),
            module: None,
            producer: Producer::BuildJavac { processor: None },
            provenance: SmolStr::new("from javac"),
        };
        let input =
            vlie_salsa::ExternalDiagnostics::new(db.db_mut(), vec![entry].into(), Arc::default());
        db.db_mut().set_external_diagnostics(input);
        assert!(file_diagnostics(db.db(), file).is_empty());
    }
}
