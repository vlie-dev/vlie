// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie-ide-change-signature` covering constructor
//! sites and implicit `super()` rewrites, delegating overload generation, and
//! Java declaration and delegating-overload rules.

mod constructors;
mod delegate;
mod rules;

use std::collections::BTreeMap;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_diagnostics::Severity;
use vlie_formatter::FormatOptions;
use vlie_gold::GoldWriter;
use vlie_hir_queries::DefKind;
use vlie_ide_change_signature::refactor_signature::options::ParameterChange;
use vlie_ide_change_signature::refactor_signature::{
    ChangeSignatureOptions, change_signature, change_signature_with_answers,
};
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{AvailabilityLevel, LanguageVersions, SourceFile, TestDb};

/// Option key-value pairs for answer-based change-signature calls.
pub(super) type Answers<'a> = &'a [(&'a str, &'a str)];

/// Shorthand for keeping existing parameter `old_index` unchanged.
pub(super) fn existing(old_index: usize) -> ParameterChange {
    ParameterChange::Existing {
        old_index,
        new_type: None,
        new_name: None,
        is_vararg: None,
    }
}

/// Shorthand for adding a non-vararg parameter with a default expression.
pub(super) fn added(ty: &str, name: &str, default_value: &str) -> ParameterChange {
    ParameterChange::Added {
        ty: ty.into(),
        name: name.into(),
        default_value: default_value.into(),
        is_vararg: false,
    }
}

/// Builds a multi-file workspace from `// file: <path>` markers.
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

/// Resolves the symbol at the first occurrence of `needle` in file 0.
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

/// Applies typed `options` to the symbol at `needle` in file 0, verifies zero
/// newly introduced error diagnostics across all workspace files, and returns
/// the rendered post-edit workspace text.
pub(super) fn apply_options(
    name: &str,
    source: &str,
    needle: &str,
    options: &ChangeSignatureOptions,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        change_signature(db, file, sym, options, &FormatOptions::default())?
    };
    apply_and_check(&mut writer, &tx, &old_errors)
}

/// Applies key-value `answers` to the symbol at `needle` in file 0, verifies
/// zero newly introduced error diagnostics, and returns the rendered text.
pub(super) fn apply_answers(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
) -> Result<String, TransactionError> {
    let mut writer = workspace(name, source);
    let old_errors = collect_error_multiset(&writer);
    let tx = {
        let db = writer.test_db().db();
        let (file, sym) = find_symbol(&writer, needle);
        let target = SymbolId::of(db, &sym).unwrap();
        let map = answers
            .iter()
            .map(|(k, v)| (SmolStr::new(k), SmolStr::new(v)))
            .collect();
        change_signature_with_answers(db, file, &target, &map, &FormatOptions::default())?
    };
    apply_and_check(&mut writer, &tx, &old_errors)
}

/// Runs `change_signature` on a `TestDb` configured with a specific target
/// Java language version (for example Java 7, 8, or 9).
pub(super) fn apply_with_java_version(
    java_version: u8,
    files: &[(&str, &str)],
    needle: &str,
    options: &ChangeSignatureOptions,
) -> Result<String, TransactionError> {
    let mut db = TestDb::new();
    let mut handles = Vec::with_capacity(files.len());
    for (path, content) in files {
        let lang = Language::from_extension(path.rsplit('.').next().unwrap());
        let (sf, _) = db.add_file_at(path, content, lang);
        handles.push(sf);
    }
    db.seal_workspace();
    let default_versions = TargetVersions {
        java: JavaVersion(java_version),
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), default_versions);
    db.db_mut().set_language_versions(lv);

    let first = handles[0];
    let offset = first
        .content(db.db())
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in {}", first.content(db.db())));
    let sym = symbol_at(db.db(), first, TextSize::try_from(offset).unwrap())
        .unwrap_or_else(|| panic!("no symbol at `{needle}`"));
    let tx = change_signature(db.db(), first, sym, options, &FormatOptions::default())?;

    let mut rendered = Vec::with_capacity(handles.len());
    for (idx, sf) in handles.iter().enumerate() {
        let fid = sf.file_id(db.db());
        let text = sf.content(db.db()).clone();
        let after = tx
            .file_edits
            .iter()
            .find(|e| e.file == fid)
            .map_or_else(|| text.to_string(), |fe| apply(&text, &fe.edits));
        let trimmed = after.trim_end().to_owned();
        if idx == 0 {
            rendered.push(trimmed);
        } else {
            rendered.push(format!("// file: {}\n{trimmed}", sf.path(db.db())));
        }
    }
    Ok(rendered.join("\n"))
}

/// Asserts that `answers` succeed with zero new diagnostics and that every
/// snippet in `expected` appears in the rendered post-edit workspace.
pub(super) fn assert_changes(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    expected: &[&str],
) {
    let text = apply_answers(name, source, needle, answers)
        .unwrap_or_else(|err| panic!("{answers:?} on {source}: {err}"));
    for part in expected {
        assert!(
            text.contains(part),
            "missing `{part}` after {answers:?}:\n{text}"
        );
    }
}

/// Asserts that `answers` are refused with a `TransactionError::Refused`
/// whose message contains `reason`.
pub(super) fn assert_refuses_reason(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    reason: &str,
) {
    match apply_answers(name, source, needle, answers) {
        Err(err @ TransactionError::Refused(_)) => {
            assert!(
                err.to_string().contains(reason),
                "expected `{reason}` in `{err}` for {answers:?}"
            );
        }
        other => panic!("expected Refused({reason}) for {answers:?}, got {other:?}"),
    }
}

fn apply_and_check(
    writer: &mut GoldWriter,
    tx: &vlie_ide_edit::transaction::RefactoringTransaction,
    old_errors: &BTreeMap<String, usize>,
) -> Result<String, TransactionError> {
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
    Ok(render_workspace(writer))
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
