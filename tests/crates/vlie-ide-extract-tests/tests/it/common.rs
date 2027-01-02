// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared helpers for `vlie-ide-extract` public-API integration tests.

use rowan::{TextRange, TextSize};
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionProvider, compute_refactoring_with_options,
};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError, apply};
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::{LanguageVersions, SourceFile, TestDb, VlieDatabase};

pub const PROVIDERS: &[&dyn CodeActionProvider] = &[&ExtractLocal];

pub fn range(text: &str, expression: &str) -> TextRange {
    let start = text
        .find(expression)
        .unwrap_or_else(|| panic!("expression `{expression}` not found in:\n{text}"));
    TextRange::at((start as u32).into(), TextSize::of(expression))
}

pub fn last_range(text: &str, expression: &str) -> TextRange {
    let start = text
        .rfind(expression)
        .unwrap_or_else(|| panic!("expression `{expression}` not found in:\n{text}"));
    TextRange::at((start as u32).into(), TextSize::of(expression))
}

pub fn cursor_at(text: &str, marker: &str) -> TextRange {
    let start = text
        .find(marker)
        .unwrap_or_else(|| panic!("marker `{marker}` not found in:\n{text}"));
    TextRange::empty((start as u32).into())
}

pub fn cursor_at_last(text: &str, marker: &str) -> TextRange {
    let start = text
        .rfind(marker)
        .unwrap_or_else(|| panic!("marker `{marker}` not found in:\n{text}"));
    TextRange::empty((start as u32).into())
}

pub fn compute_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_action_with_options(db, file, data, &[])
}

pub fn compute_action_with_options(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    compute_refactoring_with_options(
        PROVIDERS,
        db,
        file,
        data,
        &FormatOptions::default(),
        refactor_options,
    )
}

pub fn apply_tx(source: &str, tx: &RefactoringTransaction) -> String {
    apply(source, &tx.file_edits[0].edits)
}

pub fn single_java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

pub fn single_kotlin(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    (db, file)
}

pub fn set_java_version(db: &mut TestDb, file: SourceFile, release: u8) {
    let versions = LanguageVersions::new(
        db.db(),
        [(
            file.file_id(db.db()),
            TargetVersions {
                java: JavaVersion(release),
                ..Default::default()
            },
        )]
        .into_iter()
        .collect(),
        Default::default(),
    );
    db.db_mut().set_language_versions(versions);
}

pub fn db_with_java_lang_stubs() -> TestDb {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public final class Byte {}");
    db.add_java("package java.lang; public final class Short {}");
    db.add_java("package java.lang; public final class Character {}");
    db.add_java("package java.lang; public final class Integer {}");
    db.add_java("package java.lang; public final class Long {}");
    db.add_java("package java.lang; public final class Float {}");
    db.add_java("package java.lang; public final class Double {}");
    db.add_java("package java.lang; public final class Boolean {}");
    db.add_java("package java.lang; public final class String {}");
    db
}

pub fn extract_first(
    language: Language,
    source: &str,
    expression: &str,
    options: &[(String, String)],
) -> Option<Result<String, TransactionError>> {
    let mut db = db_with_java_lang_stubs();
    let file = db.add_file_lang(source, language).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, expression));
    let (_, action) = actions.first()?;
    Some(
        compute_action_with_options(db.db(), file, action, options).map(|tx| apply_tx(source, &tx)),
    )
}

pub fn extract_all_result(language: Language, source: &str, expression: &str) -> Option<String> {
    let mut db = db_with_java_lang_stubs();
    let file = db.add_file_lang(source, language).0;
    db.seal_workspace();
    let actions = ExtractLocal.offer_range(db.db(), file, range(source, expression));
    let (_, action) = actions
        .iter()
        .find(|(title, _)| title.contains("replace all"))?;
    let tx = compute_action(db.db(), file, action).ok()?;
    Some(apply_tx(source, &tx))
}
