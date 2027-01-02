// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for default argument expressions across Java and Kotlin.

mod default_expr;
mod default_kotlin;
mod default_place;
mod default_reader;

use std::collections::BTreeMap;
use std::sync::Arc;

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
use vlie_salsa::{
    AvailabilityLevel, ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry,
    LanguageVersions, PlatformArchive, SourceFile, TestDb,
};

/// Option key-value pairs for one change-signature invocation.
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

fn finish_and_verify(
    writer: &mut GoldWriter,
    old_errors: &BTreeMap<String, usize>,
    tx: &vlie_ide_edit::transaction::RefactoringTransaction,
) -> String {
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
    render_workspace(writer)
}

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
            .map(|(key, text)| (SmolStr::new(key), SmolStr::new(text)))
            .collect();
        change_signature_with_answers(db, file, &target, &map, &FormatOptions::default())?
    };
    Ok(finish_and_verify(&mut writer, &old_errors, &tx))
}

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
    Ok(finish_and_verify(&mut writer, &old_errors, &tx))
}

pub(super) fn added_param(ty: &str, name: &str, default_value: &str) -> ChangeSignatureOptions {
    ChangeSignatureOptions {
        parameters: Some(vec![ParameterChange::Added {
            ty: SmolStr::new(ty),
            name: SmolStr::new(name),
            default_value: SmolStr::new(default_value),
            is_vararg: false,
        }]),
        ..Default::default()
    }
}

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

pub(super) fn assert_refuses(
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
                "{answers:?}: expected `{reason}` in `{error}`"
            );
        }
        other => panic!("{answers:?} on {source}: {other:?}"),
    }
}

pub(super) fn assert_options_refuses(
    name: &str,
    source: &str,
    needle: &str,
    options: &ChangeSignatureOptions,
    reason: &str,
) {
    match apply_options(name, source, needle, options) {
        Err(error @ TransactionError::Refused(_)) => {
            assert!(
                error.to_string().contains(reason),
                "{options:?}: expected `{reason}` in `{error}`"
            );
        }
        other => panic!("{options:?} on {source}: {other:?}"),
    }
}

pub(super) fn change_at_releases(
    files: &[(&str, &str, u8)],
    added: &str,
) -> Result<Vec<String>, TransactionError> {
    let image = vlie_binary_archives::jdk_jar_entry().expect("a JDK");
    let mut db = TestDb::new();
    let mut jars = vec![image.clone()];
    let mut sources = Vec::new();
    let mut versions = BTreeMap::new();
    let mut by_file = BTreeMap::new();
    let mut compilations = BTreeMap::new();
    let id = |release: u8| CompilationId {
        module: format!("m{release}").into(),
        name: "main".into(),
    };
    for &(path, text, release) in files {
        let (file, id_of_file) = db.add_file_at(path, text, Language::Java);
        sources.push((file, id_of_file));
        versions.insert(
            id_of_file,
            TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        );
        by_file.insert(id_of_file, id(release));
        let archive = vlie_library_index::jdk_release_view(&image.path, u16::from(release))
            .expect("the class library of an older release");
        jars.push(JarEntry::at_release(
            archive.clone(),
            [release; 16],
            u16::from(release),
        ));
        compilations.insert(
            id(release),
            Compilation {
                archives: Some(Arc::from([])),
                depends_on: files.iter().map(|(_, _, other)| id(*other)).collect(),
                platform: Some(PlatformArchive {
                    path: archive,
                    release: Some(u16::from(release)),
                }),
                ..Default::default()
            },
        );
    }
    db.seal_workspace();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    let lang_versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(lang_versions);
    let file_comps = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(file_comps);

    let tx = {
        let db = db.db();
        let file = sources[0].0;
        let at = files[0].1.find("f()").unwrap();
        let symbol = symbol_at(db, file, TextSize::try_from(at).unwrap()).unwrap();
        let target = SymbolId::of(db, &symbol).unwrap();
        let answers = BTreeMap::from([("parameters".into(), SmolStr::new(added))]);
        change_signature_with_answers(db, file, &target, &answers, &FormatOptions::default())?
    };
    let mut texts = Vec::new();
    for &(file, id) in &sources {
        let edits = tx.file_edits.iter().find(|edits| edits.file == id);
        let text = edits.map_or_else(
            || file.content(db.db()).to_string(),
            |edits| apply(file.content(db.db()), &edits.edits),
        );
        db.set_file_text(file, &text);
        texts.push(text);
    }
    for &(file, id) in &sources {
        let report =
            vlie_analysis::compute_file_diagnostics(db.db(), file, AvailabilityLevel::FullSemantic);
        let errors: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|found| {
                vlie_salsa::diagnostic_level(db.db(), id, found.kind) == Severity::Error
            })
            .map(|found| (found.kind, found.args.clone()))
            .collect();
        assert!(errors.is_empty(), "{added}: {errors:?}\n{texts:?}");
    }
    Ok(texts)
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
