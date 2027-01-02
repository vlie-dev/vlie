// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for call-site checks, local hoisting, call rewriting,
//! Kotlin named calls, and own/recursive calls in `vlie-ide-change-signature`.

mod call_checks;
mod call_locals;
mod calls;
mod named_own;

use std::collections::BTreeMap;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::Severity;
use vlie_formatter::FormatOptions;
use vlie_gold::GoldWriter;
use vlie_hir_queries::DefKind;
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignatureOptions, change_signature, change_signature_with_answers,
};
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{AvailabilityLevel, SourceFile};

/// Option answers keyed by `OPT_*` names.
pub(super) type Answers<'a> = &'a [(&'a str, &'a str)];

pub(super) fn workspace(name: &str, source: &str) -> GoldWriter {
    let source = source.replace("// file: ", "// ===== file: ");
    let lines: Vec<String> = source
        .split('\n')
        .map(|line| {
            if line.starts_with("// ===== file: ") {
                format!("{line} =====")
            } else {
                line.to_owned()
            }
        })
        .collect();
    let wrapped = format!("// ===== file: {name} =====\n{}", lines.join("\n"));
    let language = Language::from_extension(name.rsplit('.').next().unwrap());
    GoldWriter::new(&wrapped, name, language)
}

pub(super) fn find_symbol<'db>(
    writer: &'db GoldWriter,
    needle: &str,
) -> (SourceFile, DefKind<'db>) {
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let offset = file
        .content(db)
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in {}", file.content(db)));
    let sym = symbol_at(db, file, TextSize::try_from(offset).unwrap())
        .unwrap_or_else(|| panic!("no symbol at `{needle}`"));
    (file, sym)
}

fn finish_transaction(
    writer: &mut GoldWriter,
    tx: &RefactoringTransaction,
    check_diagnostics: bool,
) -> String {
    let old_errors = if check_diagnostics {
        collect_error_multiset(writer)
    } else {
        BTreeMap::new()
    };
    let file_count = writer.files().len();
    for index in 0..file_count {
        let (fid, text) = {
            let db = writer.test_db().db();
            let sf = writer.source_file(index);
            (sf.file_id(db), sf.content(db).clone())
        };
        if let Some(fe) = tx.file_edits.iter().find(|e| e.file == fid) {
            writer.set_file_text(index, &apply(&text, &fe.edits));
        }
    }
    if check_diagnostics {
        let new_errors = collect_error_multiset(writer);
        let mut introduced = Vec::new();
        for (sig_key, &after_count) in &new_errors {
            let before_count = old_errors.get(sig_key).copied().unwrap_or(0);
            if after_count > before_count {
                introduced.push(format!("{sig_key} (+{})", after_count - before_count));
            }
        }
        assert!(
            introduced.is_empty(),
            "change_signature introduced errors!\nintroduced: {introduced:?}\nbefore: {old_errors:?}\nafter: {new_errors:?}\ntext:\n{}",
            render_workspace(writer)
        );
    }
    render_workspace(writer)
}

/// Applies `answers` to the symbol at `needle` in file 0, verifies zero new
/// error diagnostics across every workspace file, and returns the combined
/// post-edit file texts.
pub(super) fn apply_answers(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        let target = SymbolId::of(db, &sym).unwrap();
        let answers = answers
            .iter()
            .map(|(key, text)| (SmolStr::new(key), SmolStr::new(text)))
            .collect();
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())?
    };
    Ok(finish_transaction(&mut writer, &tx, true))
}

/// Applies `answers` without checking post-edit diagnostics (used only when
/// exercising parser/rewriter paths on fixtures with pre-existing Kotlin
/// diagnostic quirks).
pub(super) fn apply_answers_raw(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        let target = SymbolId::of(db, &sym).unwrap();
        let answers = answers
            .iter()
            .map(|(key, text)| (SmolStr::new(key), SmolStr::new(text)))
            .collect();
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())?
    };
    Ok(finish_transaction(&mut writer, &tx, false))
}

/// Applies typed [`ChangeSignatureOptions`] to the symbol at `needle` in file 0
/// and verifies zero new error diagnostics.
pub(super) fn apply_options(
    name: &str,
    source: &str,
    needle: &str,
    options: &ChangeSignatureOptions,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        change_signature(db, file, sym, options, &FormatOptions::default())?
    };
    Ok(finish_transaction(&mut writer, &tx, true))
}

/// Asserts that `answers` succeed with zero new diagnostics and produce every
/// substring in `expected`.
pub(super) fn assert_changes(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    expected: &[&str],
) {
    let text = apply_answers(name, source, needle, answers)
        .unwrap_or_else(|error| panic!("{answers:?} on {source}: {error}"));
    for part in expected {
        assert!(
            text.contains(part),
            "missing `{part}` after {answers:?}:\n{text}"
        );
    }
}

/// Asserts that `answers` are refused with a message containing `reason`.
pub(super) fn assert_refuses_msg(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    reason: &str,
) {
    match apply_answers(name, source, needle, answers) {
        Err(error @ TransactionError::Refused(_)) => {
            assert!(
                error.to_string().contains(reason),
                "expected `{reason}` in refusal for {answers:?}, got: {error}"
            );
        }
        other => panic!("expected refusal `{reason}` for {answers:?} on {source}, got: {other:?}"),
    }
}

/// Asserts that `answers` are refused with a [`Refusal`] matching `check`.
pub(super) fn assert_refuses_kind(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    check: impl FnOnce(&Refusal) -> bool,
    label: &str,
) {
    match apply_answers(name, source, needle, answers) {
        Err(TransactionError::Refused(refusal)) => {
            assert!(
                check(&refusal),
                "expected {label} for {answers:?}, got: {refusal:?}"
            );
        }
        other => panic!("expected {label} for {answers:?} on {source}, got: {other:?}"),
    }
}

fn collect_error_multiset(writer: &GoldWriter) -> BTreeMap<String, usize> {
    let db = writer.test_db().db();
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..writer.files().len() {
        let file = writer.source_file(i);
        let report =
            vlie_analysis::compute_file_diagnostics(db, file, AvailabilityLevel::FullSemantic);
        for d in report.diagnostics.iter() {
            let base = vlie_salsa::diagnostic_level(db, file.file_id(db), d.kind);
            let origin = vlie_salsa::source_origin(db, file.file_id(db));
            if origin.unconfigured_level(d.kind, base) == Some(Severity::Error) {
                let key = format!("{}:{} {:?}", file.path(db), d.code(), d.args);
                *out.entry(key).or_insert(0) += 1;
            }
        }
    }
    out
}

fn render_workspace(writer: &GoldWriter) -> String {
    let db = writer.test_db().db();
    let mut files = Vec::new();
    for i in 0..writer.files().len() {
        let sf = writer.source_file(i);
        let text = sf.content(db).trim_end().to_owned();
        if i == 0 {
            files.push(text);
        } else {
            files.push(format!("// file: {}\n{text}", sf.path(db)));
        }
    }
    files.join("\n")
}
