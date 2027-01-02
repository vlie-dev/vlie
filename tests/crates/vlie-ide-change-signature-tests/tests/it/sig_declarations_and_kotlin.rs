// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API unit tests for `declaration.rs`, `kotlin_decl.rs`,
//! `list_text.rs`, and `imports.rs` in `vlie-ide-change-signature`.

mod declaration;
mod kotlin_decl;
mod list_text_imports;

use std::collections::BTreeMap;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::change_signature_with_answers;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{ClasspathInput, LanguageVersions, SourceFile, TestDb};

pub(super) use crate::change_signature_public::{
    Answers, apply_answers, assert_changes, assert_refuses,
};

/// Applies `answers` and asserts that every string in `expected` is present
/// and every string in `absent` is not present in the rendered workspace.
pub(super) fn assert_changes_with_absent(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    expected: &[&str],
    absent: &[&str],
) {
    let text = apply_answers(name, source, needle, answers)
        .unwrap_or_else(|error| panic!("{answers:?} on {source}: {error}"));
    for part in expected {
        assert!(
            text.contains(part),
            "missing `{part}` after {answers:?}:\n{text}"
        );
    }
    for part in absent {
        assert!(
            !text.contains(part),
            "unexpected `{part}` after {answers:?}:\n{text}"
        );
    }
}

/// Applies `answers` to `needle` in the first file of `files`, where each file
/// has its own `(path, source, java_release)`.
pub(super) fn apply_with_java_versions(
    files: &[(&str, &str, u8)],
    needle: &str,
    answers: Answers<'_>,
) -> Result<Vec<String>, TransactionError> {
    let mut db = TestDb::new();
    let mut versions = BTreeMap::new();
    let mut sources = Vec::new();
    for &(path, text, release) in files {
        let (file, id) = db.add_file_at(path, text, Language::Java);
        versions.insert(
            id,
            TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        );
        sources.push((file, id));
    }
    db.seal_workspace();
    let image = vlie_binary_archives::jdk_jar_entry().expect("a JDK");
    let classpath = ClasspathInput::new(db.db(), vec![image.clone()].into());
    db.db_mut().set_classpath(classpath);
    let versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(versions);

    let db = db.db();
    let at = TextSize::try_from(files[0].1.find(needle).unwrap()).unwrap();
    let symbol = symbol_at(db, sources[0].0, at).unwrap();
    let target = SymbolId::of(db, &symbol).unwrap();
    let answers: BTreeMap<_, _> = answers
        .iter()
        .map(|&(key, text)| (SmolStr::new(key), SmolStr::new(text)))
        .collect();
    let tx = change_signature_with_answers(
        db,
        sources[0].0,
        &target,
        &answers,
        &FormatOptions::default(),
    )?;
    let render = |&(file, id): &(SourceFile, FileId)| {
        let edits = tx.file_edits.iter().find(|entry| entry.file == id);
        edits.map_or_else(
            || file.content(db).to_string(),
            |entry| apply(file.content(db), &entry.edits),
        )
    };
    Ok(sources.iter().map(render).collect())
}
