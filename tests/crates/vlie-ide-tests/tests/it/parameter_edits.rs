// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole files before and after each rewrite, and the reason of each
//! refusal.

use vlie_core::Language;
use vlie_gold::GoldWriter;

use rowan::TextRange;
use vlie_formatter::FormatOptions;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionProvider, compute_refactoring_with_options,
};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_ide_parameter_edits::change_signature::{
    MoveParameter, Refusal, RemoveParameter, add_default_parameter,
};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_salsa::{SourceFile, VlieDatabase};

mod default_values;
mod defaults;
mod layout;
mod moves;
mod refusals;
mod remove;

const REMOVE: &str = "Remove unused parameter";
const LEFT: &str = "left";
const RIGHT: &str = "right";

/// A workspace whose first file is `A.java` or `A.kt`, after a line
/// `// file: name` starts each further one.
fn workspace(name: &str, source: &str) -> GoldWriter {
    let source = source.replace("// file: ", "// ===== file: ");
    let source: Vec<String> = source
        .split('\n')
        .map(|line| {
            if line.starts_with("// ===== file: ") {
                format!("{line} =====")
            } else {
                line.to_owned()
            }
        })
        .collect();
    let source = format!("// ===== file: {name} =====\n{}", source.join("\n"));
    let language = Language::from_extension(name.rsplit('.').next().unwrap());
    GoldWriter::new(&source, name, language)
}

/// The actions at the first occurrence of `at` in the first file.
fn actions(workspace: &GoldWriter, at: &str) -> Vec<(String, CodeActionData)> {
    let db = workspace.test_db().db();
    let file = workspace.source_file(0);
    let start = file.content(db).find(at).unwrap();
    let range = TextRange::empty(rowan::TextSize::try_from(start).unwrap());
    let mut actions = RemoveParameter.offer_range(db, file, range);
    actions.extend(MoveParameter.offer_range(db, file, range));
    actions
}

/// The files after the action at `at` whose title contains `title`, joined
/// as [`workspace`] reads them, or why it is refused.
fn applied(name: &str, source: &str, at: &str, title: &str) -> Result<String, TransactionError> {
    let workspace = workspace(name, source);
    let actions = actions(&workspace, at);
    let (_, data) = actions
        .iter()
        .find(|(offered, _)| offered.starts_with(title) || offered.ends_with(title))
        .unwrap_or_else(|| panic!("`{title}` isn't offered at `{at}`: {actions:?}"));
    let db = workspace.test_db().db();
    let file = workspace.source_file(0);
    let edit = compute_code_action(db, file, data, &FormatOptions::default())?;
    Ok(edited(&workspace, &edit))
}

fn edited(workspace: &GoldWriter, edit: &RefactoringTransaction) -> String {
    let db = workspace.test_db().db();
    let mut files = Vec::new();
    for index in 0..workspace.files().len() {
        let source = workspace.source_file(index);
        let text = source.content(db);
        let edits = edit
            .file_edits
            .iter()
            .find(|edited| edited.file == source.file_id(db))
            .map(|edited| &edited.edits[..])
            .unwrap_or_default();
        let text = vlie_ide_edit::transaction::apply(text, edits);
        if index == 0 {
            files.push(text);
        } else {
            files.push(format!("// file: {}\n{text}", source.path(db)));
        }
    }
    files
        .iter()
        .map(|file| file.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

#[track_caller]
fn check(name: &str, source: &str, at: &str, title: &str, expected: &str) {
    match applied(name, source, at, title) {
        Ok(text) => assert_eq!(text, expected.trim_end(), "\n--- edited\n{text}\n---"),
        Err(reason) => panic!("refused, because {reason}:\n{source}"),
    }
}

#[track_caller]
fn refused(name: &str, source: &str, at: &str, title: &str, reason: &Refusal) {
    assert_eq!(
        applied(name, source, at, title),
        Err(TransactionError::Refused(reason.clone())),
        "{source}"
    );
}

/// The titles offered at `at`.
fn titles(name: &str, source: &str, at: &str) -> Vec<String> {
    actions(&workspace(name, source), at)
        .into_iter()
        .map(|(title, _)| title)
        .collect()
}

/// Resolve the same two parameter providers as the original test harness.
fn compute_code_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let providers: &[&dyn CodeActionProvider] = &[&RemoveParameter, &MoveParameter];
    compute_refactoring_with_options(providers, db, file, data, options, &[])
}
