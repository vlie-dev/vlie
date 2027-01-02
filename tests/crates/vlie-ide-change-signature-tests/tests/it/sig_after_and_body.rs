// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API unit tests covering `signature/after.rs`,
//! `signature/body.rs`, and `signature/names.rs`.

use std::collections::BTreeMap;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_formatter::FormatOptions;
use vlie_ide_change_signature::refactor_signature::change_signature_with_answers;
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{ClasspathInput, LanguageVersions, SourceFile, TestDb};

use crate::change_signature_public::{Answers, apply_answers, assert_changes, assert_refuses};

mod after;
mod body;
mod names;

/// Runs `change_signature_with_answers` against a multi-file workspace where
/// each Java file has its own target Java release.
fn apply_with_versions(
    files: &[(&str, &str, Language, u8)],
    needle: &str,
    answers: Answers<'_>,
) -> Result<Vec<String>, TransactionError> {
    let mut db = TestDb::new();
    let mut versions = BTreeMap::new();
    let mut sources = Vec::new();
    for &(path, text, lang, release) in files {
        let (file, id) = db.add_file_at(path, text, lang);
        if lang == Language::Java {
            versions.insert(
                id,
                TargetVersions {
                    java: JavaVersion(release),
                    ..Default::default()
                },
            );
        }
        sources.push((file, id));
    }
    db.seal_workspace();
    let image = vlie_binary_archives::jdk_jar_entry().expect("a JDK");
    let classpath = ClasspathInput::new(db.db(), vec![image.clone()].into());
    db.db_mut().set_classpath(classpath);
    let versions = LanguageVersions::new(db.db(), versions, TargetVersions::default());
    db.db_mut().set_language_versions(versions);

    let db = db.db();
    let at = TextSize::try_from(
        files[0]
            .1
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in {}", files[0].1)),
    )
    .unwrap();
    let symbol =
        symbol_at(db, sources[0].0, at).unwrap_or_else(|| panic!("no symbol at `{needle}`"));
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
        let edits = tx.file_edits.iter().find(|e| e.file == id);
        edits.map_or_else(
            || file.content(db).to_string(),
            |e| apply(file.content(db), &e.edits),
        )
    };
    Ok(sources.iter().map(render).collect())
}

/// Checks that `answers` succeed on a mixed-release workspace and produce all
/// `expected` fragments across the rendered files.
fn assert_changes_with_versions(
    files: &[(&str, &str, Language, u8)],
    needle: &str,
    answers: Answers<'_>,
    expected: &[&str],
) {
    let texts = apply_with_versions(files, needle, answers)
        .unwrap_or_else(|error| panic!("{answers:?}: {error}"));
    let joined = texts.join("\n// ---\n");
    for part in expected {
        assert!(
            joined.contains(part),
            "missing `{part}` after {answers:?}:\n{joined}"
        );
    }
}

/// Checks that `answers` are refused on a mixed-release workspace with a
/// message containing `reason`.
fn assert_refuses_with_versions(
    files: &[(&str, &str, Language, u8)],
    needle: &str,
    answers: Answers<'_>,
    reason: &str,
) {
    match apply_with_versions(files, needle, answers) {
        Err(error @ TransactionError::Refused(_)) => {
            assert!(error.to_string().contains(reason), "{answers:?}: {error}");
        }
        other => panic!("{answers:?}: expected refusal `{reason}`, got {other:?}"),
    }
}

/// Checks that `answers` are refused with the exact [`Refusal`] variant.
fn assert_refusal_variant(
    name: &str,
    source: &str,
    needle: &str,
    answers: Answers<'_>,
    expected: Refusal,
) {
    let actual = apply_answers(name, source, needle, answers);
    assert_eq!(
        actual,
        Err(TransactionError::Refused(expected)),
        "unexpected result for {answers:?} on {source}"
    );
}
