// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared workspace, syntax, and refactoring helpers for parameter-edit tests.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_formatter::FormatOptions;
use vlie_gold::GoldWriter;
use vlie_ide_edit::code_action_api::{
    CodeActionData, CodeActionProvider, compute_refactoring_with_options,
};
use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
use vlie_ide_parameter_edits::change_signature::call::Call;
use vlie_ide_parameter_edits::change_signature::effects::Evaluation;
use vlie_ide_parameter_edits::change_signature::{
    MoveParameter, Refusal, RemoveParameter, add_default_parameter,
};
use vlie_ide_symbol_queries::DefKind;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_parse_queries::{SyntaxNode, SyntaxToken, queries::full_cst};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

pub const REMOVE: &str = "Remove unused parameter";
pub const LEFT: &str = "left";
pub const RIGHT: &str = "right";

/// Build a multi-file workspace where `// file: <path>` starts each extra file.
pub fn workspace(name: &str, source: &str) -> GoldWriter {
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

/// Actions offered by both `RemoveParameter` and `MoveParameter` at `at` in file 0.
pub fn actions(writer: &GoldWriter, at: &str) -> Vec<(String, CodeActionData)> {
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let start = file
        .content(db)
        .find(at)
        .unwrap_or_else(|| panic!("snippet `{at}` not found in file 0"));
    let range = TextRange::empty(TextSize::try_from(start).unwrap());
    actions_at_range(db, file, range)
}

/// Actions offered by both providers at an explicit `range`.
pub fn actions_at_range(
    db: &VlieDatabase,
    file: SourceFile,
    range: TextRange,
) -> Vec<(String, CodeActionData)> {
    let mut offered = RemoveParameter.offer_range(db, file, range);
    offered.extend(MoveParameter.offer_range(db, file, range));
    offered
}

/// Compute a refactoring using `RemoveParameter` and `MoveParameter`.
pub fn compute_code_action(
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let providers: &[&dyn CodeActionProvider] = &[&RemoveParameter, &MoveParameter];
    compute_refactoring_with_options(providers, db, file, data, options, &[])
}

/// Apply the action at `at` whose title starts or ends with `title`.
pub fn applied(
    name: &str,
    source: &str,
    at: &str,
    title: &str,
) -> Result<String, TransactionError> {
    let writer = workspace(name, source);
    let offered = actions(&writer, at);
    let (_, data) = offered
        .iter()
        .find(|(text, _)| text.starts_with(title) || text.ends_with(title))
        .unwrap_or_else(|| panic!("`{title}` not offered at `{at}`: {offered:?}"));
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let tx = compute_code_action(db, file, data, &FormatOptions::default())?;
    Ok(edited(&writer, &tx))
}

/// Apply a transaction across all workspace files and join them with `// file:`.
pub fn edited(writer: &GoldWriter, tx: &RefactoringTransaction) -> String {
    let db = writer.test_db().db();
    let mut files = Vec::new();
    for index in 0..writer.files().len() {
        let source = writer.source_file(index);
        let text = source.content(db);
        let edits = tx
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
pub fn check(name: &str, source: &str, at: &str, title: &str, expected: &str) {
    match applied(name, source, at, title) {
        Ok(text) => assert_eq!(text, expected.trim_end(), "\n--- edited\n{text}\n---"),
        Err(reason) => panic!("refused because {reason}:\n{source}"),
    }
}

#[track_caller]
pub fn refused(name: &str, source: &str, at: &str, title: &str, reason: &Refusal) {
    assert_eq!(
        applied(name, source, at, title),
        Err(TransactionError::Refused(reason.clone())),
        "{source}"
    );
}

/// Titles offered at `at` in file 0.
pub fn titles(name: &str, source: &str, at: &str) -> Vec<String> {
    actions(&workspace(name, source), at)
        .into_iter()
        .map(|(title, _)| title)
        .collect()
}

/// Resolve the symbol at the first occurrence of `needle` in `file`.
pub fn symbol_at_needle<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    needle: &str,
) -> DefKind<'db> {
    let at = file
        .content(db)
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found"));
    vlie_ide_symbol_queries::navigation::symbol_at(db, file, TextSize::try_from(at).unwrap())
        .unwrap_or_else(|| panic!("no symbol at `{needle}`"))
}

/// Resolve the `SymbolId` of the declaration at `needle` in file 0.
pub fn symbol_id_at(writer: &GoldWriter, needle: &str) -> SymbolId {
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let sym = symbol_at_needle(db, file, needle);
    SymbolId::of(db, &sym).unwrap_or_else(|| panic!("no SymbolId for `{needle}`"))
}

/// Insert a defaulted parameter at `index` into function `f(` in `name`.
pub fn added_at(
    name: &str,
    source: &str,
    index: usize,
    parameter: &str,
) -> Result<String, TransactionError> {
    let writer = workspace(name, source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let function = symbol_id_at(&writer, "f(");
    let tx = add_default_parameter(db, file, &function, index, parameter)?;
    Ok(edited(&writer, &tx))
}

/// Find the first descendant `SyntaxNode` of `kind` whose trimmed text matches `text`.
pub fn find_node_text(root: &SyntaxNode, kind: SyntaxKind, text: &str) -> SyntaxNode {
    root.descendants()
        .find(|node| node.kind() == kind && node.text().to_string().trim() == text)
        .unwrap_or_else(|| panic!("node {kind:?} with text `{text}` not found in:\n{root}"))
}

/// Find the first descendant `SyntaxNode` of `kind` whose text contains `needle`.
pub fn find_node_containing(root: &SyntaxNode, kind: SyntaxKind, needle: &str) -> SyntaxNode {
    root.descendants()
        .find(|node| node.kind() == kind && node.text().to_string().contains(needle))
        .unwrap_or_else(|| panic!("node {kind:?} containing `{needle}` not found"))
}

/// Find the `SyntaxToken` at the `occurrence`-th match (0-indexed) of `needle` in `file`.
pub fn find_token_nth(
    db: &VlieDatabase,
    file: SourceFile,
    needle: &str,
    occurrence: usize,
) -> SyntaxToken {
    let root = full_cst(db, file).cst();
    let content = file.content(db);
    let (offset, _) = content
        .match_indices(needle)
        .nth(occurrence)
        .unwrap_or_else(|| panic!("occurrence {occurrence} of `{needle}` not found"));
    let pos = TextSize::try_from(offset).unwrap();
    vlie_parse_queries::positioning::token_at_offset(&root, pos)
        .right_biased()
        .unwrap_or_else(|| panic!("no token at `{needle}`"))
}

/// Parse `Call::syntax_at` for the `occurrence`-th match of `needle` in `file`.
pub fn call_syntax_nth(
    db: &VlieDatabase,
    file: SourceFile,
    needle: &str,
    occurrence: usize,
) -> Call {
    let token = find_token_nth(db, file, needle, occurrence);
    Call::syntax_at(&token)
        .unwrap_or_else(|| panic!("no call syntax at occurrence {occurrence} of `{needle}`"))
}

/// Build an `Evaluation` for `file` using the given `root`.
pub fn evaluation<'a>(
    db: &'a VlieDatabase,
    file: SourceFile,
    root: &'a SyntaxNode,
) -> Evaluation<'a> {
    Evaluation { db, file, root }
}
